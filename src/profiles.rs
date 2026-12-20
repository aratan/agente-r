//! Perfiles de proveedor con nombre (`.agent/providers.json`).
//!
//! Permiten guardar varios endpoints y cambiar entre ellos con
//! `/provider <nombre>` sin recordar URL ni token.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::provider::Backend;
use crate::session::{self, SavedSession};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Profiles {
    #[serde(default)]
    pub endpoints: BTreeMap<String, SavedSession>,
}

pub fn path(root: &Path) -> PathBuf {
    root.join(".agent").join("providers.json")
}

/// Carga los perfiles; un fichero ausente o corrupto equivale a ninguno.
pub fn load(root: &Path) -> Profiles {
    std::fs::read_to_string(path(root))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Guarda el backend activo bajo `name` (minúsculas, sin espacios).
pub fn save(root: &Path, name: &str, backend: &Backend, model: &str) -> Result<()> {
    let key = normalize(name)?;
    let mut profiles = load(root);
    profiles
        .endpoints
        .insert(key, SavedSession::capture(backend, model));
    let path = path(root);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&profiles)?)
        .with_context(|| format!("no se pudo escribir {}", path.display()))?;
    session::restrict(&path);
    Ok(())
}

/// Busca un perfil sin distinguir mayúsculas.
pub fn get(root: &Path, name: &str) -> Option<SavedSession> {
    let key = name.trim().to_lowercase();
    load(root).endpoints.remove(&key)
}

fn normalize(name: &str) -> Result<String> {
    let key = name.trim().to_lowercase();
    if key.is_empty() || key.contains(char::is_whitespace) {
        bail!("el nombre del perfil no puede estar vacío ni tener espacios");
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarda_recupera_y_lista_perfiles() {
        let ws = crate::workspace_for_tests("profiles-roundtrip");
        let casa = Backend::llamacpp("http://100.78.204.121:8083/v1").with_token_key("123456");
        let local = Backend::ollama("http://127.0.0.1:11434").with_token_key("");
        save(ws.root(), "Casa", &casa, "Qwen4-agent").unwrap();
        save(ws.root(), "local", &local, "").unwrap();

        let profiles = load(ws.root());
        assert_eq!(profiles.endpoints.len(), 2);
        let saved = get(ws.root(), "CASA").expect("búsqueda sin mayúsculas");
        assert_eq!(saved.provider, "llamacpp");
        assert_eq!(saved.url, "http://100.78.204.121:8083");
        assert_eq!(saved.token_key, "123456");
        assert_eq!(saved.model.as_deref(), Some("Qwen4-agent"));
        assert_eq!(get(ws.root(), "local").unwrap().token_key, "");
    }

    #[test]
    fn un_nombre_invalido_se_rechaza() {
        let ws = crate::workspace_for_tests("profiles-nombre");
        let backend = Backend::ollama("http://127.0.0.1:11434");
        assert!(save(ws.root(), "  ", &backend, "").is_err());
        assert!(save(ws.root(), "dos palabras", &backend, "").is_err());
    }

    #[test]
    fn sin_fichero_no_hay_perfiles() {
        let ws = crate::workspace_for_tests("profiles-vacio");
        assert!(load(ws.root()).endpoints.is_empty());
        assert!(get(ws.root(), "nada").is_none());
    }
}
