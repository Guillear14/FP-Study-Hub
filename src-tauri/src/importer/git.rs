//! Clonado / actualización de repositorios con el `git` del sistema.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::process::Command;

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

/// Nombre de carpeta seguro derivado de la URL (`https://x/y/repo.git` → `y-repo`).
pub fn repo_dir_name(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let parts: Vec<&str> = trimmed.rsplit(['/', ':']).take(2).collect();
    let raw = parts.into_iter().rev().collect::<Vec<_>>().join("-");
    let safe: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let safe = safe.trim_matches(['_', '-']).to_string();
    if safe.is_empty() { "repo".into() } else { safe }
}

/// Clona el repositorio (o hace `git pull --ff-only` si ya existe) y devuelve la ruta local.
pub async fn clone_or_pull(url: &str, repos_dir: &Path) -> AppResult<(PathBuf, String)> {
    validate_url(url)?;
    std::fs::create_dir_all(repos_dir)?;
    let dest = repos_dir.join(repo_dir_name(url));

    let (args, action): (Vec<String>, &str) = if dest.join(".git").exists() {
        (
            vec!["-C".into(), dest.to_string_lossy().into_owned(), "pull".into(), "--ff-only".into()],
            "actualizado (git pull)",
        )
    } else {
        (
            vec![
                "clone".into(),
                "--depth".into(),
                "1".into(),
                "--".into(),
                url.trim().to_string(),
                dest.to_string_lossy().into_owned(),
            ],
            "clonado",
        )
    };

    let mut cmd = Command::new("git");
    cmd.args(&args).env("GIT_TERMINAL_PROMPT", "0").kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = tokio::time::timeout(GIT_TIMEOUT, cmd.output())
        .await
        .map_err(|_| AppError::Git("la operación superó el tiempo límite de 5 minutos".into()))?
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                AppError::Git("no se encontró el ejecutable `git`. Instálalo y reinicia la app".into())
            } else {
                AppError::Io(e)
            }
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::Git(stderr.trim().lines().last().unwrap_or("error desconocido").to_string()));
    }
    Ok((dest, action.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_urls() {
        assert!(validate_url("https://github.com/user/repo.git").is_ok());
        assert!(validate_url("git@github.com:user/repo.git").is_ok());
        assert!(validate_url("--upload-pack=evil").is_err());
        assert!(validate_url("/etc/passwd").is_err());
        assert!(validate_url("https://x.com/a b").is_err());
    }

    #[test]
    fn dir_names_are_safe() {
        assert_eq!(repo_dir_name("https://github.com/user/apuntes-dam.git"), "user-apuntes-dam");
        assert_eq!(repo_dir_name("git@github.com:user/repo.git"), "user-repo");
        let traversal = repo_dir_name("https://github.com/user/../");
        assert!(!traversal.contains('.') && !traversal.contains('/'), "{traversal}");
    }
}
