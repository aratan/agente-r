//! Configuración de arranque y ayuda del CLI.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};

pub(crate) const USAGE: &str = "\
agent · agente LLM local (Ollama / llama.cpp / PolyStrata) con RAG, web,
memoria y subagentes

USO
  agent [opciones] [petición...]
  agent -i [petición...]        resuelve la petición y sigue en el REPL
  agent --goal \"objetivo\"        ejecuta un lote y persiste el progreso
  agent --goal \"objetivo\" --daemon trabaja por lotes hasta completar
  agent --daemon                 reanuda el objetivo activo y la agenda periódica
  agent --telegram               atiende Telegram (TELEGRAM_BOT_TOKEN)
  agent --voice                  conversación por micrófono y voz
  agent --webhook                escucha webhooks HTTP y dispara subagentes
  agent --tui                    conversación interactiva en TUI (ratatui)
  agent --info                   hardware, modelos y estado
  agent --pull <modelo>          descarga un modelo (máx. 3 por proyecto)

OPCIONES
  -p, --provider <backend>           ollama, llamacpp o polystrata (sin esta opción
                                     se autodetecta polystrata al arrancar)
  -m, --model <nombre>               modelo de chat (mejor para el hardware;
                                     polystrata usa su modelo de referencia)
  -w, --workspace <dir>              raíz de ficheros y shell
      --token-key <clave>            clave de API del endpoint (defecto 123456)
      --max-steps <n>                pasos por turno (defecto 15)
      --max-depth <n>                niveles de subagentes (defecto 3)
      --max-agents <n>               subagentes por sesión (defecto 12)
      --goal-attempts <n>            intentos de --goal (defecto 8)
      --no-reflect                   desactiva la consolidación (RSI)
  -i, --interactive                  tras la petición inicial, mantiene el REPL abierto
      --every <30m> --task \"...\"      añade una tarea a la agenda y sale
      --daemon-once                  ejecuta vencimientos una vez y sale
  -h, --help                         esta ayuda

ENTORNO
  OLLAMA_URL, LLAMACPP_URL, POLYSTRATA_URL, AGENT_TOKEN_KEY, AGENT_EMBED_MODEL,
  AGENT_BROWSER_PORT, AGENT_WEB_MIN_INTERVAL_MS, AGENT_MEMORY_MAX, AGENT_VISION_MODEL,
  TELEGRAM_BOT_TOKEN, AGENT_PIPER_MODEL, AGENT_WHISPER_MODEL
  AGENT_WEBHOOK_ADDR (defecto 127.0.0.1:8787), AGENT_WEBHOOK_SECRET (obligatorio
  con --webhook), AGENT_WEBHOOK_URL y AGENT_WEBHOOK_TOKEN (avisos de salida)

TUI (--tui): Enter envía · PgUp/PgDn desplazan el historial · Ctrl+W borra
      palabra · Ctrl+U limpia la línea · Ctrl+B panel · Ctrl+R relee recursos
      /proyecto <nombre> · /music <url|stop> · /opciones · /log · Ctrl+C sale

REPL: /help · /goal <texto> · /goal-resolve <id> <applied|not-applied> <evidencia>
      /model <nombre> · /models · /provider <backend|nombre> [url] [token-key]
      /provider save <nombre> · /provider list · /provider test [nombre]
      /code [on|off] (reglas de AGENTS.md al escribir código) · /info · /memory
      /improve · /new · /exit

REGLAS DE PROYECTO
  Al arrancar se cargan AGENTS.md y .agent/rules.md del workspace en el prompt
  de sistema (cada uno recortado a 6000 caracteres). `/code` lo recarga y
  recuerda aplicarlo al generar código. Si AGENTS.md falta, se crea con una
  plantilla y se lee siempre; si .gitignore falta, se crea con .* *.json *.toml
  *.yaml. Ninguno se pisa si ya existe.

AGENTES PROPIOS
  .agent/agents/<name>.md define coordinadores y subagentes (role, when, write,
  shell, delegate + instrucciones). `agent_create` los crea, `agent_list` los
  lista y `delegate` los acepta por nombre. `delegate` emite señales de tarea
  (pendiente, en_curso, terminada, fallida); `signal_send`, `signal_list` y
  `signal_wait` las usan a mano. El TUI las muestra en la columna derecha. El
  coordinador recibe cada turno la petición del usuario y las respuestas de los
  subagentes de la sesión; `/new` limpia también esa memoria.

SESIÓN
  El último `/provider` y `/model` se guardan en .agent/session.json y se
  reutilizan al arrancar; `--provider`, `--model` y `--token-key` mandan.
  Los endpoints con nombre viven en .agent/providers.json.";

#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub(crate) provider: String,
    /// `-p/--provider` explícito: manda sobre lo recordado en `.agent/`.
    pub(crate) provider_set: bool,
    pub(crate) model: Option<String>,
    pub(crate) token_key: Option<String>,
    pub(crate) workspace: PathBuf,
    pub(crate) max_steps: usize,
    pub(crate) max_depth: usize,
    pub(crate) max_agents: usize,
    pub(crate) goal_attempts: usize,
    pub(crate) reflect: bool,
    /// `-i/--interactive`: no salir tras la petición inicial.
    pub(crate) interactive: bool,
    pub(crate) info: bool,
    pub(crate) pull: Option<String>,
    pub(crate) goal: Option<String>,
    pub(crate) daemon: bool,
    pub(crate) daemon_once: bool,
    pub(crate) telegram: bool,
    pub(crate) voice: bool,
    /// `--webhook`: escucha eventos HTTP y los convierte en tareas.
    pub(crate) webhook: bool,
    /// `--tui`: conversación interactiva en TUI (ratatui).
    pub(crate) tui: bool,
    pub(crate) every: Option<String>,
    pub(crate) task: Option<String>,
    pub(crate) prompt: Vec<String>,
    /// Claves de opción escritas como flag: mandan sobre `.agent/options.json`.
    pub(crate) provided: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            provider: "ollama".into(),
            provider_set: false,
            model: None,
            token_key: None,
            workspace: PathBuf::from("."),
            max_steps: 15,
            max_depth: 3,
            max_agents: 12,
            goal_attempts: 8,
            reflect: true,
            interactive: false,
            info: false,
            pull: None,
            goal: None,
            daemon: false,
            daemon_once: false,
            telegram: false,
            voice: false,
            webhook: false,
            tui: false,
            every: None,
            task: None,
            prompt: Vec::new(),
            provided: Vec::new(),
        }
    }
}

/// Variable de entorno o valor por defecto.
pub(crate) fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

pub(crate) fn parse_args(args: Vec<String>) -> Result<Config> {
    let mut cfg = Config::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let mut value = |name: &str| -> Result<String> {
            iter.next()
                .with_context(|| format!("{name} necesita un valor"))
        };
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            "-p" | "--provider" => {
                cfg.provider = value("--provider")?;
                cfg.provider_set = true;
            }
            "-m" | "--model" => cfg.model = Some(value("--model")?),
            "--token-key" => {
                cfg.token_key = Some(value("--token-key")?);
                cfg.provided.push("token-key".into());
            }
            "-w" | "--workspace" => cfg.workspace = PathBuf::from(value("--workspace")?),
            "--max-steps" => {
                cfg.max_steps = value("--max-steps")?.parse().unwrap_or(15);
                cfg.provided.push("max-steps".into());
            }
            "--max-depth" => {
                cfg.max_depth = value("--max-depth")?.parse().unwrap_or(3);
                cfg.provided.push("max-depth".into());
            }
            "--max-agents" => {
                cfg.max_agents = value("--max-agents")?.parse().unwrap_or(12);
                cfg.provided.push("max-agents".into());
            }
            "--goal-attempts" => {
                cfg.goal_attempts = value("--goal-attempts")?.parse().unwrap_or(8);
                cfg.provided.push("goal-attempts".into());
            }
            "--no-reflect" => {
                cfg.reflect = false;
                cfg.provided.push("reflect".into());
            }
            "-i" | "--interactive" => cfg.interactive = true,
            "--info" => cfg.info = true,
            "--pull" => cfg.pull = Some(value("--pull")?),
            "--goal" => cfg.goal = Some(value("--goal")?),
            "--daemon" => cfg.daemon = true,
            "--daemon-once" => {
                cfg.daemon = true;
                cfg.daemon_once = true;
            }
            "--telegram" => cfg.telegram = true,
            "--voice" => cfg.voice = true,
            "--webhook" => cfg.webhook = true,
            "--tui" => cfg.tui = true,
            "--every" => cfg.every = Some(value("--every")?),
            "--task" => cfg.task = Some(value("--task")?),
            other if other.starts_with('-') => bail!("opción desconocida: {other} (usa --help)"),
            other => cfg.prompt.push(other.to_string()),
        }
    }
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tui_se_activa_con_bandera() {
        let cfg = parse_args(vec!["--tui".into()]).expect("argumentos válidos");
        assert!(cfg.tui);
        // Sin la bandera el modo sigue desactivado.
        assert!(!Config::default().tui);
    }

    #[test]
    fn tui_convive_con_el_restante() {
        let cfg = parse_args(vec![
            "--tui".into(),
            "-i".into(),
            "--daemon".into(),
            "-m".into(),
            "qwen".into(),
        ])
        .expect("argumentos válidos");
        assert!(cfg.tui);
        assert!(cfg.interactive);
        assert!(cfg.daemon);
        assert_eq!(cfg.model.as_deref(), Some("qwen"));
    }

    #[test]
    fn interactiva_no_se_come_la_peticion() {
        let cfg = parse_args(vec!["-i".into(), "hola".into(), "mundo".into()])
            .expect("argumentos válidos");
        assert!(cfg.interactive);
        assert_eq!(cfg.prompt, vec!["hola", "mundo"]);
    }

    #[test]
    fn interactiva_es_opcional() {
        let cfg = parse_args(vec!["--interactive".into()]).expect("argumentos válidos");
        assert!(cfg.interactive);
        assert!(cfg.prompt.is_empty());
        assert!(
            !parse_args(vec!["hola".into()])
                .expect("argumentos válidos")
                .interactive
        );
    }
}
