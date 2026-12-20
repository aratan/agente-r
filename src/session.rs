//! Recuerda el último `/provider` y `/model` en `.agent/session.json`.
//!
//! Así el arranque siguiente vuelve al mismo servidor y modelo sin repetir el
//! comando. Una bandera explícita (`--provider`, `--model`, `--token-key`)
//! siempre manda sobre lo recordado.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::provider::Backend;

/// Lo último elegido en el REPL.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSession {
    /// `ollama` o `llamacpp`.
    pub provider: String,
    pub url: String,
    pub token_key: String,
    #[serde(default)]
    pub model: Option<String>,
}

impl SavedSession {
    /// Foto del backend y modelo activos.
    pub fn capture(backend: &Backend, model: &str) -> Self {
        Self {
            provider: backend.slug().to_string(),
            url: backend.url.clone(),
            token_key: backend.token_key.clone(),
            model: (!model.trim().is_empty()).then(|| model.to_string()),
        }
    }
}

pub fn path(root: &Path) -> PathBuf {
    root.join(".agent").join("session.json")
}

/// Carga la sesión recordada; `None` si no existe, está corrupta o vacía.
pub fn load(root: &Path) -> Option<SavedSession> {
    let text = std::fs::read_to_string(path(root)).ok()?;
    let saved: SavedSession = serde_json::from_str(&text).ok()?;
    if saved.url.trim().is_empty() {
        return None;
    }
    Some(saved)
}

/// Guarda backend y modelo activos. El token es una credencial: el fichero
/// queda legible solo por el usuario (0600).
pub fn save(root: &Path, backend: &Backend, model: &str) -> Result<()> {
    let saved = SavedSession::capture(backend, model);
    let path = path(root);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&saved)?)
        .with_context(|| format!("no se pudo escribir {}", path.display()))?;
    restrict(&path);
    Ok(())
}

#[cfg(unix)]
pub(crate) fn restrict(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
pub(crate) fn restrict(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarda_y_recupera_backend_y_modelo() {
        let ws = crate::workspace_for_tests("session-roundtrip");
        let backend = Backend::llamacpp("http://100.78.204.121:8083/v1").with_token_key("");
        save(ws.root(), &backend, "Qwen4-agent").unwrap();

        let saved = load(ws.root()).expect("sesión recordada");
        assert_eq!(saved.provider, "llamacpp");
        assert_eq!(saved.url, "http://100.78.204.121:8083");
        assert_eq!(saved.token_key, "");
        assert_eq!(saved.model.as_deref(), Some("Qwen4-agent"));
    }

    #[test]
    fn sin_fichero_no_hay_sesion() {
        let ws = crate::workspace_for_tests("session-vacia");
        assert!(load(ws.root()).is_none());
    }

    #[test]
    fn un_fichero_corrupto_se_ignora() {
        let ws = crate::workspace_for_tests("session-corrupta");
        std::fs::create_dir_all(ws.root().join(".agent")).unwrap();
        std::fs::write(path(ws.root()), "{ no json").unwrap();
        assert!(load(ws.root()).is_none());
    }
}
