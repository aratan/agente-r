//! Visión sobre la pantalla: captura con `spectacle` (Linux) en `.sandbox/`,
//! lee la imagen y la manda a un modelo con visión del catálogo para que el
//! agente vea cómo quedó una GUI, una TUI, un juego o un mapa.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::models;
use crate::orchestra::Orchestra;
use crate::provider::Msg;
use crate::tools::Tool;

/// Modelo con visión preferido; el catálogo decide si está y si sirve.
pub const VISION_DEFAULT_MODEL: &str = "qwen4-vision";
/// Carpeta dentro del workspace donde se guardan las capturas.
pub const SANDBOX_DIR: &str = ".sandbox";

const DEFAULT_QUESTION: &str = "Describe lo que se ve en la captura: disposición, textos, \
controles, errores y qué cambiarías. Si es una GUI, TUI o juego, fíjate en si algo queda \
tapado, cortado, desalineado o fuera de pantalla. Sé concreto y verificable.";

pub struct VisionTool {
    pub orch: Arc<Orchestra>,
}

impl Tool for VisionTool {
    fn name(&self) -> &str {
        "vision"
    }
    fn description(&self) -> &str {
        "Mira la pantalla o una imagen: action=capture la guarda con `spectacle` en \
         .sandbox/<imagen>; action=look (defecto) captura si no das `image`, lee el PNG/JPG \
         y lo manda a un modelo con visión para describir disposición, textos, fallos y qué \
         cambiar. Usa `question` para pedir algo concreto y `source` (fullscreen|window|monitor)."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {"type": "string", "enum": ["capture", "look"]},
                "image": {"type": "string", "description": "Imagen ya existente dentro del workspace (p. ej. .sandbox/x.png)"},
                "name": {"type": "string", "description": "Nombre de la captura dentro de .sandbox (defecto pantalla-<segundos>.png)"},
                "question": {"type": "string", "description": "Qué mirar o comprobar en la imagen"},
                "source": {"type": "string", "enum": ["fullscreen", "window", "monitor"], "description": "Qué capturar (defecto fullscreen)"}
            }
        })
    }
    fn run(&self, args: &Value) -> Result<String> {
        let action = args["action"].as_str().unwrap_or("look");
        match action {
            "capture" => {
                let (rel, path) = self.capture(args)?;
                let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                Ok(format!("captura guardada en {rel} ({bytes} bytes)"))
            }
            "look" => self.look(args),
            other => bail!("acción desconocida: {other} (usa capture o look)"),
        }
    }
}

impl VisionTool {
    fn look(&self, args: &Value) -> Result<String> {
        let (rel, path) = match args["image"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            Some(image) => {
                let path = self.orch.workspace.resolve(image)?;
                if !path.is_file() {
                    bail!("no existe la imagen: {image}");
                }
                let rel = self.orch.workspace.rel(&path);
                (rel, path)
            }
            None => self.capture(args)?,
        };
        let bytes = std::fs::read(&path)
            .with_context(|| format!("no se pudo leer la imagen {}", path.display()))?;
        if bytes.is_empty() {
            bail!("la imagen {} está vacía", path.display());
        }
        let model = models::pick_vision(&self.orch.models(), &vision_preference()).ok_or_else(|| {
            anyhow!(
                "no hay modelo con visión en el catálogo de {}; arranca uno (p. ej. qwen4-vision) o define AGENT_VISION_MODEL",
                self.orch.backend().label()
            )
        })?;
        let question = args["question"]
            .as_str()
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .unwrap_or(DEFAULT_QUESTION);
        let prompt = format!(
            "Eres un revisor visual. Responde en español, concreto y verificable.\n{question}"
        );
        let msg = Msg::UserImage {
            text: prompt,
            mime: mime_for(&path).to_string(),
            b64: base64(&bytes),
        };
        let provider = self.orch.backend().provider(&model);
        let turn = provider.chat(&[msg], &[])?;
        let answer = turn.text.trim();
        if answer.is_empty() {
            bail!("el modelo con visión '{model}' no devolvió texto");
        }
        Ok(format!(
            "Imagen: {rel} · modelo con visión: {model}\n\n{answer}"
        ))
    }

    /// Guarda una captura en `.sandbox/<name>` y devuelve (ruta relativa, ruta).
    fn capture(&self, args: &Value) -> Result<(String, PathBuf)> {
        let raw = args["name"].as_str().unwrap_or("");
        let name = capture_name(raw);
        let dir = self.orch.workspace.resolve(SANDBOX_DIR)?;
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("no se pudo crear {}", dir.display()))?;
        let rel = format!("{SANDBOX_DIR}/{name}");
        let path = self.orch.workspace.resolve(&rel)?;
        let source = args["source"].as_str().unwrap_or("fullscreen");
        screenshot(&path, source)?;
        let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if len == 0 {
            let _ = std::fs::remove_file(&path);
            bail!("la captura salió vacía; ¿hay sesión gráfica activa?");
        }
        Ok((rel, path))
    }
}
fn vision_preference() -> String {
    std::env::var("AGENT_VISION_MODEL").unwrap_or_else(|_| VISION_DEFAULT_MODEL.to_string())
}
/// Nombre limpio dentro de `.sandbox`; sin rutas ni caracteres raros.
fn capture_name(raw: &str) -> String {
    let base = Path::new(raw.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let clean: String = base
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    let clean = clean.trim_matches('.').to_string();
    if clean.is_empty() {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        return format!("pantalla-{secs}.png");
    }
    if Path::new(&clean).extension().is_none() {
        format!("{clean}.png")
    } else {
        clean
    }
}
fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("bmp") => "image/bmp",
        _ => "image/png",
    }
}
/// Captura la pantalla: `spectacle` primero (KDE/Linux) y alternativas si falta
/// o falla (grim, scrot, import, ffmpeg).
fn screenshot(path: &Path, source: &str) -> Result<()> {
    let path_text = path.display().to_string();
    let mut errors: Vec<String> = Vec::new();
    let mut try_run = |bin: &str, args: &[&str]| -> bool {
        let output = match Command::new(bin).args(args).output() {
            Ok(output) => output,
            Err(err) => {
                errors.push(format!("{bin}: {err}"));
                return false;
            }
        };
        if output.status.success() && path.metadata().is_ok_and(|m| m.len() > 0) {
            return true;
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let detail = if stderr.is_empty() {
            format!("código {}", output.status)
        } else {
            stderr
        };
        errors.push(format!("{bin}: {detail}"));
        false
    };

    let flag = match source {
        "window" => "-a",
        "monitor" => "-m",
        _ => "-f",
    };
    if try_run("spectacle", &["-b", "-n", flag, "-o", &path_text]) {
        return Ok(());
    }
    if try_run("grim", &[&path_text]) {
        return Ok(());
    }
    if try_run("scrot", &["-o", &path_text]) {
        return Ok(());
    }
    if try_run("import", &["-window", "root", &path_text]) {
        return Ok(());
    }
    let display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
    if try_run(
        "ffmpeg",
        &[
            "-loglevel",
            "error",
            "-y",
            "-f",
            "x11grab",
            "-i",
            &format!("{display}.0"),
            "-frames:v",
            "1",
            &path_text,
        ],
    ) {
        return Ok(());
    }
    bail!(
        "no se pudo capturar la pantalla (instala spectacle o grim): {}",
        errors.join(" | ")
    )
}

/// Base64 estándar con relleno; evita una dependencia nueva.
fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_codifica_con_relleno() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"hola"), "aG9sYQ==");
        assert_eq!(base64(&[0xff, 0xfe, 0xfd]), "//79");
    }

    #[test]
    fn el_nombre_de_captura_queda_limpio() {
        assert_eq!(capture_name("pantalla.png"), "pantalla.png");
        assert_eq!(capture_name("juego"), "juego.png");
        assert_eq!(capture_name("../../etc/passwd"), "passwd.png");
        assert_eq!(capture_name("mi tui rara!.png"), "mituirara.png");
        let auto = capture_name("");
        assert!(auto.starts_with("pantalla-") && auto.ends_with(".png"), "{auto}");
    }

    #[test]
    fn el_mime_sale_de_la_extension() {
        assert_eq!(mime_for(Path::new("a.PNG")), "image/png");
        assert_eq!(mime_for(Path::new("a.jpg")), "image/jpeg");
        assert_eq!(mime_for(Path::new("a.webp")), "image/webp");
        assert_eq!(mime_for(Path::new("sin-extension")), "image/png");
    }
}
