//! Transporte stdio: arranca el comando del servidor, hace el handshake y lo
//! cierra al terminar. Un proceso por llamada: simple y sin estado compartido.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use super::ServerSpec;

/// Segundos que damos al servidor antes de matarlo (`timeout`).
const TIMEOUT_SECS: &str = "30";

pub fn request(spec: &ServerSpec, method: &str, params: Value) -> Result<Value> {
    let command = spec
        .command
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .ok_or_else(|| anyhow::anyhow!("el servidor MCP no tiene `command` ni `url`"))?;

    // `timeout` acota la vida del servidor; las lecturas bloqueadas terminan en EOF.
    let mut child = Command::new("timeout")
        .arg("--kill-after=2")
        .arg(TIMEOUT_SECS)
        .arg(command)
        .args(&spec.args)
        .envs(&spec.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("no se pudo arrancar '{command}'"))?;

    let mut stdin = child.stdin.take().expect("stdin del servidor MCP");
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout del servidor MCP"));
    let stderr = child.stderr.take();
    // Drenar stderr evita que el servidor se bloquee si escribe mucho.
    let drain = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut stream) = stderr {
            let _ = stream.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).trim().to_string()
    });

    let outcome = session(&mut stdin, &mut stdout, method, params);
    let _ = child.kill();
    let _ = child.wait();
    let log = drain.join().unwrap_or_default();

    match outcome {
        Ok(value) => super::reply(value),
        Err(err) if log.is_empty() => Err(err),
        Err(err) => Err(err.context(format!("stderr del servidor: {log}"))),
    }
}

fn session(
    stdin: &mut ChildStdin,
    stdout: &mut BufReader<ChildStdout>,
    method: &str,
    params: Value,
) -> Result<Value> {
    send(stdin, Some(1), "initialize", &super::init_params())?;
    let _ = read(stdout, 1)?;
    send(stdin, None, "notifications/initialized", &json!({}))?;
    send(stdin, Some(2), method, &params)?;
    read(stdout, 2)
}

fn send(stdin: &mut ChildStdin, id: Option<u64>, method: &str, params: &Value) -> Result<()> {
    let mut message = json!({ "jsonrpc": "2.0", "method": method, "params": params });
    if let Some(id) = id {
        message["id"] = json!(id);
    }
    writeln!(stdin, "{message}").context("no se pudo escribir al servidor MCP")?;
    stdin
        .flush()
        .context("no se pudo escribir al servidor MCP")?;
    Ok(())
}

fn read(stdout: &mut BufReader<ChildStdout>, id: u64) -> Result<Value> {
    let mut line = String::new();
    loop {
        line.clear();
        let bytes = stdout
            .read_line(&mut line)
            .context("no se pudo leer del servidor MCP")?;
        if bytes == 0 {
            bail!(
                "el servidor MCP cerró la conexión antes de responder (timeout de {TIMEOUT_SECS}s o error de arranque)"
            );
        }
        let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if message.get("id").and_then(Value::as_u64) == Some(id) {
            return Ok(message);
        }
    }
}
