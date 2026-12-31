//! Servidor HTTP mínimo del webhook: parseo, autenticación y respuestas JSON.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::{SyncSender, TrySendError};

use serde_json::{Value, json};

use super::{Event, Store, parse_event};

const MAX_HEADER: usize = 16 * 1024;
const MAX_BODY: usize = 32 * 1024;

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.trim())
    }
}

enum Reject {
    BadRequest(&'static str),
    TooLarge,
    Read,
}

impl Reject {
    fn code(&self) -> u16 {
        match self {
            Reject::BadRequest(_) => 400,
            Reject::TooLarge => 413,
            Reject::Read => 408,
        }
    }
    fn reason(&self) -> &'static str {
        match self {
            Reject::BadRequest(_) => "Bad Request",
            Reject::TooLarge => "Payload Too Large",
            Reject::Read => "Request Timeout",
        }
    }
    fn message(&self) -> &'static str {
        match self {
            Reject::BadRequest(msg) => msg,
            Reject::TooLarge => "petición demasiado grande",
            Reject::Read => "no se pudo leer la petición",
        }
    }
}

pub(super) fn handle(
    stream: &mut TcpStream,
    secret: &str,
    store: &mut Store,
    tx: &SyncSender<Event>,
) {
    let req = match read_request(stream) {
        Ok(req) => req,
        Err(err) => {
            respond(
                stream,
                err.code(),
                err.reason(),
                &json!({"ok": false, "error": err.message()}),
            );
            return;
        }
    };
    let is_hook = req.path == "/hook" || req.path == "/webhook";
    match req.method.as_str() {
        "GET" if req.path == "/health" => {
            respond(stream, 200, "OK", &json!({"ok": true, "service": "agent-webhook"}));
        }
        "POST" if is_hook => post_event(stream, &req, secret, store, tx),
        _ if is_hook => respond(
            stream,
            405,
            "Method Not Allowed",
            &json!({"ok": false, "error": "usa POST /hook"}),
        ),
        _ => respond(
            stream,
            404,
            "Not Found",
            &json!({"ok": false, "error": "ruta desconocida"}),
        ),
    }
}

fn post_event(
    stream: &mut TcpStream,
    req: &Request,
    secret: &str,
    store: &mut Store,
    tx: &SyncSender<Event>,
) {
    if !authorized(req, secret) {
        respond(
            stream,
            401,
            "Unauthorized",
            &json!({"ok": false, "error": "secreto inválido"}),
        );
        return;
    }
    let key = req
        .header("x-webhook-id")
        .or_else(|| req.header("idempotency-key"));
    let event = match parse_event(&req.body, key) {
        Ok(event) => event,
        Err(err) => {
            respond(
                stream,
                400,
                "Bad Request",
                &json!({"ok": false, "error": format!("{err:#}")}),
            );
            return;
        }
    };
    if let Some(key) = key
        && store.contains(key.trim())
    {
        respond(
            stream,
            200,
            "OK",
            &json!({"ok": true, "duplicate": true, "id": event.id}),
        );
        return;
    }
    match tx.try_send(event.clone()) {
        Ok(()) => {
            if let Some(key) = key {
                store.record(key.trim());
            }
            respond(stream, 202, "Accepted", &json!({"ok": true, "id": event.id}));
        }
        Err(TrySendError::Full(_)) => respond(
            stream,
            429,
            "Too Many Requests",
            &json!({"ok": false, "error": "cola de eventos llena"}),
        ),
        Err(TrySendError::Disconnected(_)) => respond(
            stream,
            503,
            "Service Unavailable",
            &json!({"ok": false, "error": "el worker de eventos no está disponible"}),
        ),
    }
}

fn authorized(req: &Request, secret: &str) -> bool {
    if let Some(value) = req.header("x-webhook-secret") {
        return constant_eq(value, secret);
    }
    if let Some(value) = req.header("authorization") {
        if let Some(token) = value
            .strip_prefix("Bearer ")
            .or_else(|| value.strip_prefix("bearer "))
        {
            return constant_eq(token.trim(), secret);
        }
    }
    false
}

fn constant_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = if a.len() == b.len() { 0u8 } else { 1u8 };
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= x ^ y;
    }
    diff == 0
}

fn read_request(stream: &mut TcpStream) -> Result<Request, Reject> {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = find(&buf, b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > MAX_HEADER {
            return Err(Reject::TooLarge);
        }
        let n = stream.read(&mut chunk).map_err(|_| Reject::Read)?;
        if n == 0 {
            return Err(Reject::BadRequest("petición incompleta"));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = std::str::from_utf8(&buf[..header_end])
        .map_err(|_| Reject::BadRequest("cabeceras no UTF-8"))?;
    let mut lines = head.split("\r\n");
    let first = lines
        .next()
        .ok_or(Reject::BadRequest("sin línea de petición"))?;
    let mut parts = first.split_whitespace();
    let method = parts.next().ok_or(Reject::BadRequest("sin método"))?.to_string();
    let path = parts.next().ok_or(Reject::BadRequest("sin ruta"))?;
    let path = path.split('?').next().unwrap_or(path).to_string();
    let mut headers = Vec::new();
    let mut length = 0usize;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim().to_string();
        if name == "content-length" {
            length = value
                .parse()
                .map_err(|_| Reject::BadRequest("content-length no válido"))?;
        }
        headers.push((name, value));
    }
    if length > MAX_BODY {
        return Err(Reject::TooLarge);
    }
    let start = header_end + 4;
    while buf.len() < start + length {
        let n = stream.read(&mut chunk).map_err(|_| Reject::Read)?;
        if n == 0 {
            return Err(Reject::BadRequest("cuerpo incompleto"));
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > start + MAX_BODY {
            return Err(Reject::TooLarge);
        }
    }
    let body = String::from_utf8(buf[start..start + length].to_vec())
        .map_err(|_| Reject::BadRequest("cuerpo no UTF-8"))?;
    Ok(Request {
        method,
        path,
        headers,
        body,
    })
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn respond(stream: &mut TcpStream, code: u16, reason: &str, body: &Value) {
    let payload = body.to_string();
    let head = format!("HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", payload.len());
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(payload.as_bytes());
    let _ = stream.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(headers: Vec<(&str, &str)>) -> Request {
        Request {
            method: "POST".into(),
            path: "/hook".into(),
            headers: headers
                .into_iter()
                .map(|(k, v)| (k.to_lowercase(), v.to_string()))
                .collect(),
            body: String::new(),
        }
    }

    #[test]
    fn autoriza_por_cabecera_o_bearer() {
        assert!(authorized(
            &request(vec![("x-webhook-secret", "s3creta")]),
            "s3creta"
        ));
        assert!(authorized(
            &request(vec![("authorization", "Bearer s3creta")]),
            "s3creta"
        ));
        assert!(!authorized(
            &request(vec![("x-webhook-secret", "otra")]),
            "s3creta"
        ));
        assert!(!authorized(&request(vec![]), "s3creta"));
    }
}
