use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tauri::ipc::Channel;
use tauri::State;

use super::Db;
use crate::error::{AppError, AppResult};
use crate::importer::{self, ai, git};
use crate::models::{AiConfig, ImportProgress, ImportRequest, ImportSource, ImportSummary};
use crate::AppPaths;

/// Máximo de archivos enviados al LLM por importación (para que no tarde minutos).
const MAX_AI_FILES: usize = 8;

/// Estado global de la importación: solo una a la vez y cancelable desde la UI.
#[derive(Default)]
pub struct ImportState {
    running: AtomicBool,
    cancel: Arc<AtomicBool>,
}

/// Libera el candado de importación aunque el comando termine con error o pánico.
struct RunningGuard<'a>(&'a AtomicBool);

impl Drop for RunningGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Quita el prefijo `\\?\` que añade `canonicalize` en Windows.
fn display_path(p: &Path) -> String {
    let s = p.display().to_string();
    s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s)
}

fn check_cancel(cancel: &AtomicBool) -> AppResult<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(AppError::Cancelled)
    } else {
        Ok(())
    }
}

#[tauri::command]
pub async fn import_source(
    db: State<'_, Db>,
    paths: State<'_, AppPaths>,
    state: State<'_, ImportState>,
    request: ImportRequest,
    on_progress: Channel<ImportProgress>,
) -> AppResult<ImportSummary> {
    if state.running.swap(true, Ordering::SeqCst) {
        return Err(AppError::Validation("Ya hay una importación en curso".into()));
    }
    let _guard = RunningGuard(&state.running);
    state.cancel.store(false, Ordering::SeqCst);
    let cancel = Arc::clone(&state.cancel);

    let report = move |stage: &'static str, message: String, current: usize, total: usize| {
        // Si la ventana ya no escucha, el progreso simplemente se pierde.
        let _ = on_progress.send(ImportProgress { stage, message, current, total });
    };
    let mut summary = ImportSummary::default();

    // 1. Resolver la carpeta raíz (clonando si es un repositorio) y su origen estable.
    let (root, origin): (PathBuf, String) = match &request.source {
        ImportSource::Git { url } => {
            report("git", format!("Sincronizando {}", url.trim()), 0, 0);
            let (path, action) = git::clone_or_pull(url, &paths.repos_dir, &cancel).await?;
            summary.git_action = Some(action);
            (path, git::normalize_url(url))
        }
        ImportSource::Folder { path } => {
            let p = PathBuf::from(path.trim());
            if !p.is_dir() {
                return Err(AppError::Validation(format!("La carpeta «{path}» no existe")));
            }
            let canonical = p.canonicalize().unwrap_or(p);
            let origin = display_path(&canonical);
            (canonical, origin)
        }
    };
    summary.root = display_path(&root);
    check_cancel(&cancel)?;

    // 2. Escanear y analizar fuera del hilo async (E/S de disco y CPU).
    let extensions = importer::normalize_extensions(&request.extensions);
    let scan_root = root.clone();
    let scan_cancel = Arc::clone(&cancel);
    let scan_report = report.clone();
    let (files, warnings) = tauri::async_runtime::spawn_blocking(move || {
        let mut w = Vec::new();
        let files = importer::scan_with(&scan_root, &extensions, &mut w, &scan_cancel, &mut |n, rel| {
            scan_report("scan", format!("Analizando {rel}"), n, 0);
        });
        files.map(|f| (f, w))
    })
    .await
    .map_err(|e| AppError::Task(e.to_string()))??;
    summary.warnings.extend(warnings);
    summary.files_scanned = files.len() as i64;
    report("scan", format!("{} archivos analizados", files.len()), files.len(), files.len());
    if files.is_empty() {
        summary.warnings.push("No se encontraron archivos con las extensiones seleccionadas.".into());
        report("done", "Sin archivos que importar".into(), 0, 0);
        return Ok(summary);
    }

    // 3. Enriquecimiento IA opcional (solo archivos nuevos o modificados; nunca bloquea la importación).
    let mut ai_cards = HashMap::new();
    if request.use_ai {
        let cfg = request.ai.clone().unwrap_or(AiConfig {
            endpoint: ai::DEFAULT_ENDPOINT.into(),
            model: ai::DEFAULT_MODEL.into(),
            api_key: None,
        });
        report("ai", "Comprobando el servicio de IA".into(), 0, 0);
        let status = ai::status(&cfg.endpoint, cfg.api_key.as_deref()).await;
        if !status.available {
            summary.warnings.push(format!(
                "IA local no disponible ({}). Se usó solo la generación determinista offline.",
                status.message
            ));
        } else {
            let hashes: Vec<String> = files.iter().map(|f| f.hash.clone()).collect();
            let existing = db.run(move |conn| importer::existing_hashes(conn, &hashes)).await?;
            let http = ai::client(Duration::from_secs(180))?;
            let candidates: Vec<usize> = files
                .iter()
                .enumerate()
                .filter(|(_, f)| !existing.contains(&f.hash) && f.content.trim().len() > 200)
                .map(|(i, _)| i)
                .take(MAX_AI_FILES)
                .collect();
            let total = candidates.len();
            for (n, idx) in candidates.into_iter().enumerate() {
                let f = &files[idx];
                report("ai", format!("IA: {}", f.rel_path), n + 1, total);
                let result = tokio::select! {
                    r = ai::generate_cards(&http, &cfg, &f.rel_path, &f.language, &f.content) => r,
                    _ = git::cancelled(&cancel) => return Err(AppError::Cancelled),
                };
                match result {
                    Ok(cards) => {
                        ai_cards.insert(idx, cards);
                    }
                    Err(e) => summary.warnings.push(format!("IA en {}: {e}", f.rel_path)),
                }
            }
        }
    }
    check_cancel(&cancel)?;

    // 4. Persistir todo en una transacción (fuera del hilo principal).
    report("save", "Guardando apuntes y flashcards".into(), 0, 0);
    let target = request.target_module_id;
    let summary = db
        .run(move |conn| {
            importer::persist(conn, &files, &ai_cards, target, &origin, &mut summary)?;
            Ok(summary)
        })
        .await?;
    report("done", "Importación completada".into(), 1, 1);
    Ok(summary)
}

/// Pide cancelar la importación en curso. Devuelve `false` si no había ninguna.
#[tauri::command]
pub fn cancel_import(state: State<'_, ImportState>) -> bool {
    if state.running.load(Ordering::SeqCst) {
        state.cancel.store(true, Ordering::SeqCst);
        true
    } else {
        false
    }
}
