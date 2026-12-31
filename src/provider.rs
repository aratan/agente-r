//! Patrón **Strategy**: un único contrato (`LlmProvider`) para tres backends locales.
//!
//! - `Ollama` habla la API nativa `/api/chat` (puerto 11434).
//! - `LlamaCpp` es un **Adapter** sobre `llama-server`, que expone la API compatible
//!   con OpenAI `/v1/chat/completions` (puerto 8083).
//! - `PolyStrata` expone esa misma API compatible con OpenAI (puerto 8081), así que
//!   reutiliza el adaptador `LlamaCpp`: mismo cable, otro servidor y otro puerto.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

/// Llamada a herramienta pedida por el modelo.
#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: Value,
}

/// Mensaje neutro: cada proveedor lo traduce a su formato de cable.
#[derive(Debug, Clone)]
pub enum Msg {
    System(String),
    User(String),
    /// Turno de usuario con una imagen adjunta (base64 sin prefijo).
    UserImage {
        text: String,
        mime: String,
        b64: String,
    },
    Assistant {
        text: String,
        calls: Vec<ToolCall>,
    },
    Tool {
        id: String,
        name: String,
        content: String,
    },
}

/// Respuesta de un turno del modelo.
#[derive(Debug, Clone)]
pub struct Turn {
    pub text: String,
    pub calls: Vec<ToolCall>,
}

pub trait LlmProvider: Send + Sync {
    /// `tools` son definiciones neutras: `{name, description, parameters}`.
    fn chat(&self, msgs: &[Msg], tools: &[Value]) -> Result<Turn>;
}

/// Backend elegido en el arranque: sabe fabricar proveedores con otro modelo,
/// lo que permite que cada subagente use el modelo que le corresponde.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ollama,
    LlamaCpp,
    /// PolyStrata (`strata-poly`): servidor local compatible con OpenAI.
    PolyStrata,
}

/// Clave de API por defecto del endpoint (llama.cpp `--api-key`).
pub const DEFAULT_TOKEN_KEY: &str = "123456";

/// Dirección por defecto del motor PolyStrata (`serve/server.py --port`).
pub const POLYSTRATA_DEFAULT_URL: &str = "http://127.0.0.1:8081";

/// Modelo de referencia de PolyStrata: el que suele estar cargado en el motor.
pub const POLYSTRATA_DEFAULT_MODEL: &str = "qwen4-35b-a3b-ud-iq2_xs";

#[derive(Debug, Clone)]
pub struct Backend {
    pub kind: Kind,
    pub url: String,
    /// Clave enviada como `Authorization: Bearer`; vacía = sin cabecera.
    pub token_key: String,
}

impl Backend {
    pub fn ollama(url: impl Into<String>) -> Self {
        Self {
            kind: Kind::Ollama,
            url: url.into().trim().trim_end_matches('/').to_string(),
            token_key: DEFAULT_TOKEN_KEY.to_string(),
        }
    }

    pub fn llamacpp(url: impl Into<String>) -> Self {
        Self {
            kind: Kind::LlamaCpp,
            url: openai_base(url),
            token_key: DEFAULT_TOKEN_KEY.to_string(),
        }
    }

    /// PolyStrata habla el mismo cable OpenAI que llama-server, así que se
    /// diferencia solo en la URL por defecto y en el modelo de referencia.
    pub fn polystrata(url: impl Into<String>) -> Self {
        Self {
            kind: Kind::PolyStrata,
            url: openai_base(url),
            // PolyStrata ignora `Authorization`, pero enviar la clave por defecto
            // no lo rompe y evita una rama extra si algún día la llegara a pedir.
            token_key: DEFAULT_TOKEN_KEY.to_string(),
        }
    }

    /// Fija la clave del endpoint (`--token-key` / `AGENT_TOKEN_KEY`).
    pub fn with_token_key(mut self, key: impl Into<String>) -> Self {
        self.token_key = key.into().trim().to_string();
        self
    }

    pub fn provider(&self, model: &str) -> Box<dyn LlmProvider> {
        match self.kind {
            Kind::Ollama => Box::new(Ollama::new(self.url.clone(), model, self.token_key.clone())),
            // PolyStrata es compatible con OpenAI: mismo adaptador, otro servidor.
            Kind::LlamaCpp | Kind::PolyStrata => Box::new(LlamaCpp::new(
                self.url.clone(),
                model,
                self.token_key.clone(),
            )),
        }
    }

    pub fn label(&self) -> &'static str {
        match self.kind {
            Kind::Ollama => "ollama",
            Kind::LlamaCpp => "llama.cpp",
            Kind::PolyStrata => "polystrata",
        }
    }

    /// Identificador estable para guardar la sesión (`session.json`).
    pub fn slug(&self) -> &'static str {
        match self.kind {
            Kind::Ollama => "ollama",
            Kind::LlamaCpp => "llamacpp",
            Kind::PolyStrata => "polystrata",
        }
    }

    /// Modelo de referencia cuando el usuario no pide ninguno.
    pub fn default_model(&self) -> Option<&'static str> {
        match self.kind {
            Kind::PolyStrata => Some(POLYSTRATA_DEFAULT_MODEL),
            Kind::Ollama | Kind::LlamaCpp => None,
        }
    }
}

/// Normaliza la base de un servidor OpenAI-compatible: sin barra final y sin
/// duplicar el `/v1` que el adaptador añade por su cuenta.
fn openai_base(url: impl Into<String>) -> String {
    let url = url.into();
    let base = url.trim().trim_end_matches('/');
    base.strip_suffix("/v1").unwrap_or(base).to_string()
}

/// Proveedor de embeddings (solo Ollama): permite RAG semántico.
#[derive(Debug, Clone)]
pub struct Embedder {
    base: String,
    model: String,
    http: ureq::Agent,
}

impl Embedder {
    /// Devuelve un embedder solo si el servidor tiene un modelo de embeddings.
    pub fn probe(base: &str, preferred: &str) -> Option<Self> {
        let base = base.trim_end_matches('/');
        let tags = get_json(&http_agent(), &format!("{base}/api/tags"), None)?;
        let names: Vec<String> = tags["models"]
            .as_array()?
            .iter()
            .filter_map(|m| m["name"].as_str().map(|s| s.to_string()))
            .collect();
        let model = names
            .iter()
            .find(|n| n.starts_with(preferred))
            .or_else(|| {
                names
                    .iter()
                    .find(|n| n.contains("embed") || n.contains("bert"))
            })?
            .clone();
        Some(Self {
            base: base.to_string(),
            model,
            http: http_agent(),
        })
    }

    pub fn label(&self) -> String {
        format!("{} · {}", self.model, self.base)
    }

    pub fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let body = json!({"model": self.model, "input": text});
        let value = post_json(&self.http, &format!("{}/api/embed", self.base), &body, None)?;
        let vector: Vec<f32> = value["embeddings"]
            .as_array()
            .and_then(|e| e.first())
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_f64().map(|f| f as f32))
                    .collect()
            })
            .unwrap_or_default();
        if vector.is_empty() {
            bail!("el modelo de embeddings no devolvió vector");
        }
        Ok(vector)
    }
}

fn http_agent() -> ureq::Agent {
    // Los modelos locales pueden tardar; el timeout global es holgado.
    // Los errores HTTP se inspeccionan aquí para poder mostrar el cuerpo del servidor.
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(600)))
        .http_status_as_error(false)
        .build();
    ureq::Agent::new_with_config(config)
}

fn post_json(
    agent: &ureq::Agent,
    url: &str,
    body: &Value,
    token_key: Option<&str>,
) -> Result<Value> {
    let mut res = authorized(agent.post(url), token_key)
        .send_json(body)
        .with_context(|| format!("no se pudo conectar con {url}"))?;
    let status = res.status().as_u16();
    let text = res
        .body_mut()
        .read_to_string()
        .with_context(|| format!("respuesta ilegible de {url}"))?;
    if !(200..300).contains(&status) {
        bail!("{url} respondió HTTP {status}: {}", head(&text, 400));
    }
    serde_json::from_str(&text).with_context(|| {
        format!(
            "respuesta no-JSON de {url}: {}",
            text.chars().take(300).collect::<String>()
        )
    })
}

fn get_json(agent: &ureq::Agent, url: &str, token_key: Option<&str>) -> Option<Value> {
    let mut res = authorized(agent.get(url), token_key).call().ok()?;
    let text = res.body_mut().read_to_string().ok()?;
    serde_json::from_str(&text).ok()
}

/// Añade `Authorization: Bearer <clave>` si hay clave configurada.
fn authorized<B>(
    builder: ureq::RequestBuilder<B>,
    token_key: Option<&str>,
) -> ureq::RequestBuilder<B> {
    match token_key.map(str::trim).filter(|key| !key.is_empty()) {
        Some(key) => builder.header("Authorization", format!("Bearer {key}")),
        None => builder,
    }
}

fn wrap_tools(tools: &[Value]) -> Value {
    Value::Array(
        tools
            .iter()
            .map(|t| json!({"type": "function", "function": t}))
            .collect(),
    )
}

/// Algunos modelos devuelven los argumentos como objeto y otros como string JSON.
fn args_of(value: &Value) -> Value {
    match value {
        Value::Object(_) => value.clone(),
        Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
        _ => json!({}),
    }
}

fn head(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

// ---------------------------------------------------------------------------
// Ollama (API nativa)
// ---------------------------------------------------------------------------

pub struct Ollama {
    base: String,
    model: String,
    token_key: String,
    http: ureq::Agent,
}

impl Ollama {
    pub fn new(
        base: impl Into<String>,
        model: impl Into<String>,
        token_key: impl Into<String>,
    ) -> Self {
        Self {
            base: base.into().trim_end_matches('/').to_string(),
            model: model.into(),
            token_key: token_key.into(),
            http: http_agent(),
        }
    }
}

fn to_ollama(m: &Msg) -> Value {
    match m {
        Msg::System(t) => json!({"role": "system", "content": t}),
        Msg::User(t) => json!({"role": "user", "content": t}),
        Msg::UserImage { text, b64, .. } => {
            json!({"role": "user", "content": text, "images": [b64]})
        }
        Msg::Assistant { text, calls } => {
            let mut msg = json!({"role": "assistant", "content": text});
            if !calls.is_empty() {
                msg["tool_calls"] = Value::Array(
                    calls
                        .iter()
                        .map(|c| json!({"function": {"name": c.name, "arguments": c.args}}))
                        .collect(),
                );
            }
            msg
        }
        Msg::Tool { content, .. } => json!({"role": "tool", "content": content}),
    }
}

impl LlmProvider for Ollama {
    fn chat(&self, msgs: &[Msg], tools: &[Value]) -> Result<Turn> {
        if self.model.is_empty() {
            bail!("modelo vacío para Ollama (usa --model o arranca `ollama pull`)");
        }
        let messages: Vec<Value> = msgs.iter().map(to_ollama).collect();
        let mut body = json!({"model": self.model, "stream": false, "messages": messages});
        if !tools.is_empty() {
            body["tools"] = wrap_tools(tools);
        }
        let v = post_json(
            &self.http,
            &format!("{}/api/chat", self.base),
            &body,
            Some(&self.token_key),
        )?;
        let message = &v["message"];
        Ok(Turn {
            text: message["content"].as_str().unwrap_or_default().to_string(),
            calls: parse_calls(&message["tool_calls"], |i| format!("call_{i}")),
        })
    }
}

// ---------------------------------------------------------------------------
// llama.cpp (llama-server, compatible OpenAI)
// ---------------------------------------------------------------------------

pub struct LlamaCpp {
    base: String,
    model: String,
    token_key: String,
    http: ureq::Agent,
}

impl LlamaCpp {
    pub fn new(
        base: impl Into<String>,
        model: impl Into<String>,
        token_key: impl Into<String>,
    ) -> Self {
        Self {
            base: base.into().trim_end_matches('/').to_string(),
            model: model.into(),
            token_key: token_key.into(),
            http: http_agent(),
        }
    }
}

fn to_openai(m: &Msg) -> Value {
    match m {
        Msg::System(t) => json!({"role": "system", "content": t}),
        Msg::User(t) => json!({"role": "user", "content": t}),
        Msg::UserImage { text, mime, b64 } => json!({
            "role": "user",
            "content": [
                {"type": "text", "text": text},
                {"type": "image_url", "image_url": {"url": format!("data:{mime};base64,{b64}")}}
            ]
        }),
        Msg::Assistant { text, calls } => {
            let mut msg = json!({"role": "assistant", "content": text});
            if !calls.is_empty() {
                msg["tool_calls"] = Value::Array(
                    calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c.id,
                                "type": "function",
                                "function": {"name": c.name, "arguments": c.args.to_string()}
                            })
                        })
                        .collect(),
                );
            }
            msg
        }
        Msg::Tool { id, name, content } => {
            json!({"role": "tool", "tool_call_id": id, "name": name, "content": content})
        }
    }
}

impl LlmProvider for LlamaCpp {
    fn chat(&self, msgs: &[Msg], tools: &[Value]) -> Result<Turn> {
        let messages: Vec<Value> = msgs.iter().map(to_openai).collect();
        let mut body = json!({"model": self.model, "stream": false, "messages": messages});
        if !tools.is_empty() {
            body["tools"] = wrap_tools(tools);
        }
        let url = format!("{}/v1/chat/completions", self.base);
        let v = match post_json(&self.http, &url, &body, Some(&self.token_key)) {
            Ok(v) => v,
            // llama-swap corta la conexión mientras cambia de modelo; un
            // reintento tras la recarga evita perder el turno.
            Err(err) if transient(&err) => {
                std::thread::sleep(Duration::from_millis(800));
                post_json(&self.http, &url, &body, Some(&self.token_key))?
            }
            Err(err) => return Err(err),
        };
        if let Some(err) = v["error"]["message"].as_str() {
            bail!("llama.cpp: {}", head(err, 400));
        }
        let message = &v["choices"][0]["message"];
        Ok(Turn {
            text: message["content"].as_str().unwrap_or_default().to_string(),
            calls: parse_calls(&message["tool_calls"], |i| format!("call_{i}")),
        })
    }
}

/// Fallo pasajero de llama-swap al cargar o cambiar de modelo.
fn transient(err: &anyhow::Error) -> bool {
    let text = format!("{err:#}");
    [
        "proxy error",
        "Failed to read connection",
        "server is shutting down",
        "HTTP 502",
        "HTTP 503",
        "HTTP 504",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}

fn parse_calls(list: &Value, fallback_id: impl Fn(usize) -> String) -> Vec<ToolCall> {
    let Some(arr) = list.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .enumerate()
        .filter_map(|(i, call)| {
            let function = &call["function"];
            let name = function["name"].as_str()?.to_string();
            let id = match call["id"].as_str() {
                Some(id) if !id.is_empty() => id.to_string(),
                _ => fallback_id(i),
            };
            Some(ToolCall {
                id,
                name,
                args: args_of(&function["arguments"]),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_clave_del_endpoint_es_123456_por_defecto() {
        let backend = Backend::llamacpp("http://127.0.0.1:8083/");
        assert_eq!(backend.token_key, DEFAULT_TOKEN_KEY);
        assert_eq!(backend.token_key, "123456");
        let backend = backend.with_token_key("  secreta  ");
        assert_eq!(backend.token_key, "secreta");
    }

    #[test]
    fn la_url_de_llamacpp_acepta_la_raiz_v1() {
        for url in [
            "http://host:8083",
            "http://host:8083/",
            "http://host:8083/v1",
            "http://host:8083/v1/",
        ] {
            assert_eq!(Backend::llamacpp(url).url, "http://host:8083", "{url}");
        }
    }

    #[test]
    fn distingue_el_fallo_pasajero_de_llama_swap() {
        assert!(transient(&anyhow::anyhow!(
            "http://x/v1/chat/completions respondió HTTP 500: proxy error: Failed to read connection"
        )));
        assert!(transient(&anyhow::anyhow!(
            "HTTP 503: server is shutting down"
        )));
        assert!(!transient(&anyhow::anyhow!(
            "HTTP 400: model 'x' not found"
        )));
    }

    #[test]
    fn argumentos_string_y_objeto_se_normalizan() {
        assert_eq!(args_of(&json!("{\"a\":1}")), json!({"a": 1}));
        assert_eq!(args_of(&json!({"b": 2})), json!({"b": 2}));
        assert_eq!(args_of(&Value::Null), json!({}));
    }

    #[test]
    fn tool_calls_sin_id_reciben_id_sintetico() {
        let calls = parse_calls(
            &json!([{"function": {"name": "shell", "arguments": {"command": "ls"}}}]),
            |i| format!("call_{i}"),
        );
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "call_0");
        assert_eq!(calls[0].args["command"], "ls");
    }

    #[test]
    fn la_imagen_se_serializa_en_cada_api() {
        let msg = Msg::UserImage {
            text: "¿qué ves?".into(),
            mime: "image/png".into(),
            b64: "aG9sYQ==".into(),
        };
        let openai = to_openai(&msg);
        assert_eq!(openai["content"][0]["type"], "text");
        assert_eq!(
            openai["content"][1]["image_url"]["url"],
            "data:image/png;base64,aG9sYQ=="
        );
        let ollama = to_ollama(&msg);
        assert_eq!(ollama["images"][0], "aG9sYQ==");
        assert_eq!(ollama["content"], "¿qué ves?");
    }

    #[test]
    fn polystrata_normaliza_la_url_como_llamacpp() {
        for url in [
            "http://host:8081",
            "http://host:8081/",
            "http://host:8081/v1",
            "http://host:8081/v1/",
        ] {
            assert_eq!(Backend::polystrata(url).url, "http://host:8081", "{url}");
        }
    }

    #[test]
    fn polystrata_tiene_slug_propio_y_modelo_de_referencia() {
        let backend = Backend::polystrata(POLYSTRATA_DEFAULT_URL);
        assert_eq!(backend.label(), "polystrata");
        assert_eq!(backend.slug(), "polystrata");
        assert_eq!(backend.kind, Kind::PolyStrata);
        assert_eq!(backend.default_model(), Some(POLYSTRATA_DEFAULT_MODEL));
        // El resto de backends no impone modelo: se eligen por hardware.
        assert_eq!(Backend::ollama("http://h:11434").default_model(), None);
        assert_eq!(Backend::llamacpp("http://h:8083").default_model(), None);
    }
}
