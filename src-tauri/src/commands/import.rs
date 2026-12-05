use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use tauri::State;

use super::Db;
use crate::db::lock;
use crate::error::{AppError, AppResult};
use crate::importer::{self, ai, git};
use crate::models::{AiConfig, ImportRequest, ImportSource, ImportSummary};
use crate::AppPaths;

/// Máximo de archivos enviados al LLM por importación (para que no tarde minutos).
const MAX_AI_FILES: usize = 8;

#[tauri::command]
pub async fn import_source(
    db: State<'_, Db>,
    paths: State<'_, AppPaths>,
    request: ImportRequest,
) -> AppResult<ImportSummary> {
    let mut summary = ImportSummary::default();

    // 1. Resolver la carpeta raíz (clonando si es un repositorio).
    let root: PathBuf = match &request.source {
        ImportSource::Git { url } => {
            let (path, action) = git::clone_or_pull(url, &paths.repos_dir).await?;
            summary.git_action = Some(action);
            path
        }
        ImportSource::Folder { path } => {
            let p = PathBuf::from(path.trim());
            if !p.is_dir() {
                return Err(AppError::Validation(format!("La carpeta «{path}» no existe")));
            }
            p
        }
    };
    summary.root = root.display().to_string();

    // 2. Escanear y analizar fuera del hilo async (E/S de disco).
    let extensions = importer::normalize_extensions(&request.extensions);
    let scan_root = root.clone();
    let (files, warnings) = tauri::async_runtime::spawn_blocking(move || {
        let mut w = Vec::new();
        let f = importer::scan(&scan_root, &extensions, &mut w);
        (f, w)
    })
    .await
    .map_err(|e| AppError::Validation(format!("Fallo al escanear la carpeta: {e}")))?;
    summary.warnings.extend(warnings);
    summary.files_scanned = files.len() as i64;
    if files.is_empty() {
        summary.warnings.push("No se encontraron archivos con las extensiones seleccionadas.".into());
        return Ok(summary);
    }

    // 3. Enriquecimiento IA opcional (solo archivos nuevos; nunca bloquea la importación).
    let mut ai_cards = HashMap::new();
    if request.use_ai {
        let cfg = request.ai.clone().unwrap_or(AiConfig {
            endpoint: ai::DEFAULT_ENDPOINT.into(),
            model: ai::DEFAULT_MODEL.into(),
            api_key: None,
        });
        let status = ai::status(&cfg.endpoint, cfg.api_key.as_deref()).await;
        if !status.available {
            summary.warnings.push(format!(
                "IA local no disponible ({}). Se usó solo la generación determinista offline.",
                status.message
            ));
        } else {
            let existing = importer::existing_hashes(&*lock(&db)?, &files)?;
            let http = ai::client(Duration::from_secs(180))?;
            let candidates = files
                .iter()
                .enumerate()
                .filter(|(_, f)| !existing.contains(&f.hash) && f.content.trim().len() > 200)
                .take(MAX_AI_FILES);
            for (idx, f) in candidates {
                match ai::generate_cards(&http, &cfg, &f.rel_path, &f.language, &f.content).await {
                    Ok(cards) => {
                        ai_cards.insert(idx, cards);
                    }
                    Err(e) => summary.warnings.push(format!("IA en {}: {e}", f.rel_path)),
                }
            }
        }
    }

    // 4. Persistir todo en una transacción.
    {
        let mut conn = lock(&db)?;
        importer::persist(&mut conn, &files, &ai_cards, request.target_module_id, &mut summary)?;
    }
    Ok(summary)
}
