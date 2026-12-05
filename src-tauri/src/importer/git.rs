//! Clonado / actualización de repositorios con el `git` del sistema.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::process::Command;

use crate::db::sha256;
use crate::error::{AppError, AppResult};

const GIT_TIMEOUT: Duration = Duration::from_secs(300);

/// Valida la URL para que no pueda interpretarse como opción de `git`.
pub fn validate_url(url: &str) -> AppResult<()> {
    let url = url.trim();
    let allowed = ["https://", "http://", "ssh://", "git@", "file://"];
    if url.is_empty() || url.starts_with('-') || !allowed.iter().any(|p| url.starts_with(p)) {
        return Err(AppError::Validation(
            "URL de repositorio no válida (usa https://, ssh:// o git@...)".into(),
        ));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppError::Validation("La URL no puede contener espacios".into()));
    }
    Ok(())
}

/// Forma canónica de una URL de repositorio para compararlas:
/// `https://GitHub.com/User/Repo.git/` → `https://github.com/user/repo`.
pub fn normalize_url(url: &str) -> String {
    url.trim().trim_end_matches('/').trim_end_matches(".git").trim_end_matches('/').to_lowercase()
}

/// Nombre de carpeta seguro y único por URL: `https://x/y/repo.git` → `y-repo-1a2b3c4d`.
///
/// El sufijo (hash de la URL normalizada) evita que `github.com/a/b` y `gitlab.com/a/b`
/// compartan carpeta y que se haga `pull` del repositorio equivocado.
pub fn repo_dir_name(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let parts: Vec<&str> = trimmed.rsplit(['/', ':']).take(2).collect();
    let raw = parts.into_iter().rev().collect::<Vec<_>>().join("-");
    let safe: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let safe = safe.trim_matches(['_', '-']);
    let base = if safe.is_empty() { "repo" } else { safe };
    let hash = sha256(&[&normalize_url(url)]);
    format!("{base}-{}", &hash[..8])
}

fn git_command(args: &[String]) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(args)
        // Nunca pedir credenciales: ni por terminal ni con la ventana de Git Credential Manager.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Resuelve cuando `cancel` pasa a `true` (sondeo cada 200 ms).
pub async fn cancelled(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Ejecuta `git` con tiempo límite y cancelación. Al cancelar, el proceso se mata
/// (`kill_on_drop`) porque su future se descarta.
async fn run_git(args: Vec<String>, cancel: &AtomicBool) -> AppResult<std::process::Output> {
    let mut cmd = git_command(&args);
    let output = tokio::select! {
        r = tokio::time::timeout(GIT_TIMEOUT, cmd.output()) => r,
        _ = cancelled(cancel) => return Err(AppError::Cancelled),
    };
    output
        .map_err(|_| AppError::Git("la operación superó el tiempo límite de 5 minutos".into()))?
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                AppError::Git("no se encontró el ejecutable `git`. Instálalo y reinicia la app".into())
            } else {
                AppError::Io(e)
            }
        })
}

fn git_error(output: &std::process::Output) -> AppError {
    let stderr = String::from_utf8_lossy(&output.stderr);
    AppError::Git(stderr.trim().lines().last().unwrap_or("error desconocido").to_string())
}

/// Clona el repositorio (o hace `git pull --ff-only` si ya existe) y devuelve la ruta local.
pub async fn clone_or_pull(url: &str, repos_dir: &Path, cancel: &AtomicBool) -> AppResult<(PathBuf, String)> {
    validate_url(url)?;
    std::fs::create_dir_all(repos_dir)?;
    let dest = repos_dir.join(repo_dir_name(url));
    let dest_str = dest.to_string_lossy().into_owned();

    if dest.join(".git").exists() {
        // Defensa adicional: la carpeta debe apuntar al mismo remoto.
        let out = run_git(vec!["-C".into(), dest_str.clone(), "remote".into(), "get-url".into(), "origin".into()], cancel)
            .await?;
        let origin = String::from_utf8_lossy(&out.stdout);
        if !out.status.success() || normalize_url(&origin) != normalize_url(url) {
            return Err(AppError::Git(format!(
                "la carpeta local {} apunta a otro remoto ({}). Bórrala para volver a clonar",
                dest.display(),
                origin.trim()
            )));
        }
        let out = run_git(vec!["-C".into(), dest_str, "pull".into(), "--ff-only".into()], cancel).await?;
        if !out.status.success() {
            return Err(git_error(&out));
        }
        return Ok((dest, "actualizado (git pull)".into()));
    }

    let args = vec!["clone".into(), "--depth".into(), "1".into(), "--".into(), url.trim().to_string(), dest_str];
    match run_git(args, cancel).await {
        Ok(out) if out.status.success() => Ok((dest, "clonado".into())),
        other => {
            // Un clon fallido o cancelado deja una carpeta a medias que rompería el siguiente `pull`.
            if dest.exists() {
                let _ = std::fs::remove_dir_all(&dest);
            }
            Err(match other {
                Ok(out) => git_error(&out),
                Err(e) => e,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_urls() {
        assert!(validate_url("https://github.com/user/repo.git").is_ok());
        assert!(validate_url("git@github.com:user/repo.git").is_ok());
        assert!(validate_url("--upload-pack=evil").is_err());
        assert!(validate_url("ext::sh -c touch% /tmp/pwned").is_err());
        assert!(validate_url("/etc/passwd").is_err());
        assert!(validate_url("https://x.com/a b").is_err());
        assert!(validate_url("").is_err());
    }

    #[test]
    fn dir_names_are_safe_and_unique_per_host() {
        let a = repo_dir_name("https://github.com/user/apuntes-dam.git");
        assert!(a.starts_with("user-apuntes-dam-"), "{a}");
        assert_eq!(a.len(), "user-apuntes-dam-".len() + 8);
        // Misma URL escrita de otra forma → misma carpeta.
        assert_eq!(a, repo_dir_name("https://GitHub.com/user/apuntes-dam/"));
        // Mismo owner/repo en otro host → otra carpeta.
        assert_ne!(a, repo_dir_name("https://gitlab.com/user/apuntes-dam.git"));
        assert!(repo_dir_name("git@github.com:user/repo.git").starts_with("user-repo-"));

        let traversal = repo_dir_name("https://github.com/user/../");
        assert!(!traversal.contains('.') && !traversal.contains('/') && !traversal.contains('\\'), "{traversal}");
    }

    #[test]
    fn normalizes_urls() {
        assert_eq!(normalize_url(" https://GitHub.com/User/Repo.git/ \n"), "https://github.com/user/repo");
        assert_eq!(normalize_url("https://github.com/user/repo"), normalize_url("https://github.com/user/repo.git"));
    }
}
