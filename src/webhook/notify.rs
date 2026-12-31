//! Webhook de salida: avisa a `AGENT_WEBHOOK_URL` de eventos del agente.

use std::io::Write;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde_json::json;

use super::now_secs;

/// Avisa a `AGENT_WEBHOOK_URL` de un evento del agente; si no hay URL, no hace nada.
pub fn notify(event: &str, text: &str) {
    if let Err(err) = try_notify(event, text) {
        eprintln!("aviso webhook saliente: {err:#}");
    }
}

fn try_notify(event: &str, text: &str) -> Result<()> {
    let Ok(url) = std::env::var("AGENT_WEBHOOK_URL") else {
        return Ok(());
    };
    let url = url.trim();
    if url.is_empty() {
        return Ok(());
    }
    let token = std::env::var("AGENT_WEBHOOK_TOKEN")
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    send(url, token.as_deref(), event, text)
}

fn send(url: &str, token: Option<&str>, event: &str, text: &str) -> Result<()> {
    let payload = json!({
        "event": event,
        "text": clip(text, 8000),
        "at": now_secs()
    })
    .to_string();
    let mut cmd = Command::new("curl");
    cmd.args([
        "-sS",
        "-m",
        "10",
        "-X",
        "POST",
        "-H",
        "Content-Type: application/json",
    ]);
    if let Some(token) = token {
        cmd.arg("-H").arg(format!("Authorization: Bearer {token}"));
    }
    cmd.arg("--data-binary")
        .arg("@-")
        .arg("--")
        .arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .context("no se pudo ejecutar curl para el webhook saliente")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(payload.as_bytes())
            .context("no se pudo enviar el cuerpo al webhook")?;
    }
    let out = child.wait_with_output().context("curl del webhook falló")?;
    if !out.status.success() {
        bail!("curl: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars().take(max).collect::<String>() + "…"
}
