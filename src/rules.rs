//! Reglas de proyecto que viajan en el prompt de sistema.
//!
//! Se cargan dos ficheros, en este orden: `AGENTS.md` (raíz del workspace) y
//! `.agent/rules.md` (reglas locales, no versionadas). Cada uno se recorta
//! para no comerse la ventana de un modelo local pequeño.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Tope por fichero de reglas: ~1.500 tokens, barato frente a los 64k de
/// contexto por defecto y suficiente para un `AGENTS.md` normal.
pub const MAX_FILE_CHARS: usize = 6_000;

/// Plantilla inicial cuando el workspace no tiene `AGENTS.md`.
pub const DEFAULT_AGENTS_MD: &str = "\
# AGENTS.md — Reglas del proyecto

Estas reglas se cargan SIEMPRE en el prompt de sistema del agente.
Edítalas para adaptarlas a este proyecto:

- Describe en una o dos líneas qué hace el proyecto.
- Indica cómo compilar, probar y verificar los cambios.
- Anota convenciones de formato, capas y errores que deban respetarse.
- Mantén el fichero corto: se recorta a 6000 caracteres.
";

/// `.gitignore` inicial si el workspace no tiene ninguno.
pub const DEFAULT_GITIGNORE: &str = ".*\n*.json\n*.toml\n*.yaml\n";

/// Crea `AGENTS.md` y `.gitignore` en la raíz del workspace si faltan.
/// No pisa ninguno de los dos si ya existen.
pub fn ensure_files(root: &Path) -> Result<()> {
    let agents = root.join("AGENTS.md");
    if !agents.exists() {
        std::fs::write(&agents, DEFAULT_AGENTS_MD)
            .with_context(|| format!("no se pudo crear {}", agents.display()))?;
    }
    let ignore = root.join(".gitignore");
    if !ignore.exists() {
        std::fs::write(&ignore, DEFAULT_GITIGNORE)
            .with_context(|| format!("no se pudo crear {}", ignore.display()))?;
    }
    Ok(())
}

/// Reglas vigentes en un workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRules {
    /// Bloque formateado listo para pegar al prompt de sistema.
    pub block: String,
    /// Ficheros cargados, en orden de precedencia.
    pub files: Vec<String>,
}

impl ProjectRules {
    pub fn summary(&self) -> String {
        self.files.join(" + ")
    }
}

/// Recuerda que las reglas no son decorativas cuando se escribe código.
pub const CODE_DIRECTIVE: &str = "\
Modo código activo: al crear o modificar código aplica ESTRICTAMENTE las reglas del proyecto \
de arriba (tamaño de fichero, capas, verificación con el compilador, estilo y errores). \
Si una regla choca con lo pedido, dilo antes de escribir en vez de ignorarla.";

/// Ficheros de reglas y su etiqueta, en orden de precedencia.
pub fn rule_files(root: &Path) -> Vec<(&'static str, PathBuf)> {
    vec![
        ("AGENTS.md", root.join("AGENTS.md")),
        (".agent/rules.md", root.join(".agent").join("rules.md")),
    ]
}

/// Carga las reglas presentes en el workspace; `None` si no hay ninguna.
pub fn load(root: &Path) -> Option<ProjectRules> {
    let mut block = String::from("Reglas del proyecto (obligatorias en este workspace):");
    let mut files = Vec::new();
    for (label, path) in rule_files(root) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        block.push_str(&format!("\n\n### {label}\n{}", capped(&text)));
        files.push(label.to_string());
    }
    if files.is_empty() {
        return None;
    }
    Some(ProjectRules { block, files })
}

/// Recorta sin aplanar líneas: el markdown de las reglas se lee mejor tal cual.
fn capped(text: &str) -> String {
    if text.chars().count() <= MAX_FILE_CHARS {
        return text.trim_end().to_string();
    }
    let mut out: String = text.chars().take(MAX_FILE_CHARS).collect();
    out.push_str(&format!("\n[recortado a {MAX_FILE_CHARS} caracteres]"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_ficheros_no_hay_bloque() {
        let ws = crate::workspace_for_tests("rules-vacio");
        assert!(load(ws.root()).is_none());
    }

    #[test]
    fn carga_agents_y_reglas_locales_en_orden() {
        let ws = crate::workspace_for_tests("rules-orden");
        std::fs::write(ws.root().join("AGENTS.md"), "# Reglas\nlímite 300 líneas").unwrap();
        std::fs::create_dir_all(ws.root().join(".agent")).unwrap();
        std::fs::write(ws.root().join(".agent/rules.md"), "usa rustfmt").unwrap();

        let rules = load(ws.root()).expect("hay reglas");
        assert_eq!(rules.files, vec!["AGENTS.md", ".agent/rules.md"]);
        let agents_at = rules.block.find("límite 300 líneas").unwrap();
        let local_at = rules.block.find("usa rustfmt").unwrap();
        assert!(agents_at < local_at, "AGENTS.md va primero");
        assert!(rules.block.contains("usa rustfmt"));
    }

    #[test]
    fn un_fichero_vacio_se_ignora() {
        let ws = crate::workspace_for_tests("rules-vacio-md");
        std::fs::write(ws.root().join("AGENTS.md"), "  \n\t").unwrap();
        assert!(load(ws.root()).is_none());
    }

    #[test]
    fn crea_agents_md_y_gitignore_si_faltan_sin_pisar() {
        let ws = crate::workspace_for_tests("rules-ensure");
        let root = ws.root();
        ensure_files(root).unwrap();
        assert!(root.join("AGENTS.md").is_file());
        let ignore = std::fs::read_to_string(root.join(".gitignore")).unwrap();
        assert!(ignore.contains(".*"));
        assert!(ignore.contains("*.json"));
        assert!(ignore.contains("*.toml"));
        assert!(ignore.contains("*.yaml"));
        // Se lee siempre: el AGENTS.md recién creado aparece en las reglas.
        assert!(load(root).unwrap().files.contains(&"AGENTS.md".to_string()));

        // No pisa lo que el usuario ya tenía escrito.
        std::fs::write(root.join("AGENTS.md"), "MIS REGLAS").unwrap();
        std::fs::write(root.join(".gitignore"), "/target\n").unwrap();
        ensure_files(root).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("AGENTS.md")).unwrap(),
            "MIS REGLAS"
        );
        assert_eq!(
            std::fs::read_to_string(root.join(".gitignore")).unwrap(),
            "/target\n"
        );
    }

    #[test]
    fn el_tope_recorta_y_conserva_la_cabecera() {
        let ws = crate::workspace_for_tests("rules-tope");
        let largo = "A".repeat(MAX_FILE_CHARS + 500);
        std::fs::write(ws.root().join("AGENTS.md"), format!("CABECERA\n{largo}")).unwrap();
        let rules = load(ws.root()).unwrap();
        assert!(rules.block.contains("CABECERA"));
        assert!(rules.block.contains("recortado"));
        assert!(rules.block.chars().count() < MAX_FILE_CHARS + 1_000);
    }
}
