//! Transporte remoto: Streamable HTTP. Cada mensaje es un POST JSON-RPC; la
//! respuesta puede ser JSON o un flujo SSE (`text/event-stream`).

use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use super::ServerSpec;

/// Segundos por petición HTTP.
const TIMEOUT_SECS: u64 = 30;

pub fn request(spec: &ServerSpec, method: &str, params: Value) -> Result<Value> {
    let url = spec
        .url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .ok_or_else(|| anyhow::anyhow!("el servidor MCP no tiene `url`"))?;
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(TIMEOUT_SECS)))
        .http_status_as_error(false)
        .build();
    let agent = ureq::Agent::new_with_config(agent);

    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": super::init_params(),
    });
    let (_, session) = post(&agent, spec, url, None, init)?;
    post(
        &agent,
        spec,
        url,
        session.as_deref(),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )?;
    let call = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": method,
        "params": params,
    });
    let (value, _) = post(&agent, spec, url, session.as_deref(), call)?;
    super::reply(value)
}

/// Un POST JSON-RPC. Devuelve el mensaje y el `Mcp-Session-Id` si lo hay.
fn post(
    agent: &ureq::Agent,
    spec: &ServerSpec,
    url: &str,
    session: Option<&str>,
    body: Value,
) -> Result<(Value, Option<String>)> {
    let mut request = agent
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", super::PROTOCOL);
    for (name, value) in &spec.headers {
        request = request.header(name.as_str(), value.as_str());
    }
    if let Some(session) = session {
        request = request.header("Mcp-Session-Id", session);
    }

    let mut response = request
        .send_json(body)
        .with_context(|| format!("no se pudo conectar con {url}"))?;
    let status = response.status().as_u16();
    let session = response
        .headers()
        .get("Mcp-Session-Id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let is_sse = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .map(|value| value.to_ascii_lowercase().contains("text/event-stream"))
        .unwrap_or(false);
    let text = response
        .body_mut()
        .read_to_string()
        .with_context(|| format!("respuesta ilegible de {url}"))?;

    if !(200..300).contains(&status) {
        bail!("{url} respondió HTTP {status}: {}", head(&text));
    }
    if text.trim().is_empty() {
        return Ok((Value::Null, session));
    }
    let value = if is_sse {
        sse(&text)?
    } else {
        serde_json::from_str(&text)
            .with_context(|| format!("respuesta no-JSON de {url}: {}", head(&text)))?
    };
    Ok((value, session))
}

/// Primer mensaje SSE que trae `result` o `error`.
fn sse(text: &str) -> Result<Value> {
    let mut data = String::new();
    let mut found: Option<Value> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("data:") {
            data.push_str(rest.trim_start());
            continue;
        }
        if line.trim().is_empty() && !data.is_empty() {
            if found.is_none() {
                found = relevant(&data);
            }
            data.clear();
        }
    }
    if found.is_none() {
        found = relevant(data.trim());
    }
    found.ok_or_else(|| {
        anyhow::anyhow!(
            "el servidor MCP remoto no envió un mensaje de respuesta: {}",
            head(text)
        )
    })
}

fn relevant(raw: &str) -> Option<Value> {
    if raw.is_empty() {
        return None;
    }
    let value = serde_json::from_str::<Value>(raw).ok()?;
    if value.get("result").is_some() || value.get("error").is_some() {
        Some(value)
    } else {
        None
    }
}

fn head(text: &str) -> String {
    text.chars().take(300).collect()
}
