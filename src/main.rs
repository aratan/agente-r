//! CLI del agente local: un turno, REPL, meta persistente, agenda y canales
//! (Telegram y voz).

mod agent;
mod agents;
mod app;
mod browser;
mod cli;
mod daemon;
mod daemon_lock;
mod ext;
mod goals;
mod hardware;
mod info;
mod loop_guard;
mod mcp;
mod media;
mod memory;
mod models;
mod options;
mod orchestra;
mod profiles;
mod provider;
mod repl;
mod rules;
mod scheduler;
mod session;
mod signals;
mod startup;
mod switching;
mod tools;
mod tui;
mod vision;
mod web;
mod webhook;

#[cfg(test)]
pub use tools::workspace_for_tests;

use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};

use crate::browser::Browser;
use crate::daemon_lock::DaemonLock;
use crate::goals::GoalState;
use crate::hardware::Specs;
use crate::memory::Memory;
use crate::models::{Downloads, MAX_DOWNLOADS, Role};
use crate::orchestra::{Limits, Orchestra};
use crate::provider::{Embedder, Kind};
use crate::scheduler::Scheduler;
use crate::tools::Workspace;
use crate::web::WebState;

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut cfg = cli::parse_args(std::env::args().skip(1).collect())?;

    let workspace = Workspace::new(&cfg.workspace)?;
    // AGENTS.md se crea si falta y se lee siempre; .gitignore idem.
    rules::ensure_files(workspace.root())?;
    // Lo guardado desde el TUI (`/max-steps 20`) cuenta salvo flag explícito.
    options::apply(&mut cfg, workspace.root());
    let (backend, models) = startup::connect(&mut cfg, workspace.root())?;

    let specs = Specs::detect();

    // Descarga de modelos con el tope de 3 por proyecto.
    if let Some(name) = &cfg.pull {
        if backend.kind != Kind::Ollama {
            bail!(
                "--pull solo funciona con Ollama; en llama.cpp y PolyStrata \
                 el GGUF se coloca a mano"
            );
        }
        let mut ledger = Downloads::open(models::ledger_path(workspace.root()))?;
        if models.iter().any(|m| &m.id == name) {
            println!("'{name}' ya está instalado");
            return Ok(());
        }
        ledger.ensure_slot(name)?;
        println!("descargando {name}…");
        let message = models::pull_ollama(&backend.url, name)?;
        ledger.record(name)?;
        println!("{message} · descargas {}/{MAX_DOWNLOADS}", ledger.used());
        return Ok(());
    }

    let memory_max = std::env::var("AGENT_MEMORY_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(500usize);
    let memory = Arc::new(Mutex::new(Memory::open(
        workspace.root().join(".agent").join("memory.json"),
        memory_max,
    )?));

    let embed_model = cli::env_or("AGENT_EMBED_MODEL", "nomic-embed-text");
    // Solo Ollama publica `/api/tags`, que es lo que exige el sondeo del
    // embeddings: con llama.cpp y PolyStrata el RAG queda léxico (BM25).
    let embedder = match backend.kind {
        Kind::Ollama => Embedder::probe(&backend.url, &embed_model),
        Kind::LlamaCpp | Kind::PolyStrata => None,
    };

    // Rellena vectores pendientes (sesiones que guardaron sin embeddings).
    // Se acumulan y se guardan en un solo paso: un guardado por recuerdo
    // reescribía el fichero entero N veces.
    if let Some(embedder) = &embedder {
        let pending = memory
            .lock()
            .map(|mem| mem.pending_vectors(64))
            .unwrap_or_default();
        let mut filled: Vec<(String, Vec<f32>)> = Vec::new();
        for id in pending {
            let text = memory.lock().ok().and_then(|mem| mem.text_of(&id));
            let Some(text) = text else { continue };
            if let Ok(vector) = embedder.embed(&text) {
                filled.push((id, vector));
            }
        }
        if !filled.is_empty()
            && let Ok(mut mem) = memory.lock()
        {
            let _ = mem.set_vector_many(filled);
        }
    }

    // Contexto asumido por inferencia (AGENT_CONTEXT): entra en el cálculo de
    // slots, porque la KV cache se lleva tanta memoria como los pesos.
    let context_tokens = std::env::var("AGENT_CONTEXT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(64 * 1024);

    let goal = Arc::new(GoalState::open(goals::state_path(workspace.root()))?);
    let orchestra = Arc::new(Orchestra::new(
        backend.clone(),
        specs.clone(),
        models.clone(),
        workspace.clone(),
        memory.clone(),
        Arc::new(Mutex::new(None::<Browser>)),
        Arc::new(Mutex::new(WebState::new())),
        embedder.clone(),
        goal.clone(),
        Limits {
            max_depth: cfg.max_depth,
            max_agents: cfg.max_agents,
            steps: cfg.max_steps,
            reflect: cfg.reflect,
            context_tokens,
        },
    ));

    if cfg.info {
        println!("{}", info::block(&orchestra));
        return Ok(());
    }

    // Modelo de chat: nunca un modelo de embeddings (bug de la v0.1).
    let model = match &cfg.model {
        Some(name) => match models::resolve(&models, name) {
            Some(found) if found.is_embedding() => bail!(
                "'{name}' es un modelo de embeddings y no sirve para chat; usa `/models` para ver los válidos"
            ),
            Some(found) => {
                if found.id != *name {
                    eprintln!(
                        "aviso: el servidor llama al modelo '{}'; se usa ese id",
                        found.id
                    );
                }
                found.id.clone()
            }
            None => {
                if !models.is_empty() {
                    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
                    eprintln!(
                        "aviso: '{name}' no está en el catálogo de {}; disponibles: {}",
                        backend.url,
                        ids.join(", ")
                    );
                }
                name.clone()
            }
        },
        None => {
            // PolyStrata arranca con su modelo de referencia; si el motor no lo
            // anuncia, se cae a la elección por hardware de siempre.
            let picked = models::startup(&models, backend.default_model(), Role::Planner, &specs)
                .unwrap_or_default();
            if picked.is_empty() {
                bail!("no hay ningún modelo de chat instalado en {}", backend.url);
            }
            picked
        }
    };

    if cfg.daemon {
        let scheduler = Scheduler::open(scheduler::schedule_path(workspace.root()))?;
        return daemon::run(
            &orchestra,
            scheduler,
            cfg.daemon_once,
            cfg.goal.as_deref(),
            cfg.goal_attempts,
        );
    }

    if let (Some(every), Some(task)) = (&cfg.every, &cfg.task) {
        let secs = scheduler::parse_interval(every)
            .ok_or_else(|| anyhow::anyhow!("intervalo no válido: {every}"))?;
        let mut sched = Scheduler::open(scheduler::schedule_path(workspace.root()))?;
        let created = sched.add(task, secs, "worker")?;
        println!(
            "tarea {} programada cada {} · ejecútala con --daemon",
            created.id,
            scheduler::human_interval(created.every_secs)
        );
        return Ok(());
    }

    if cfg.tui {
        let agent = app::build_agent(&orchestra, &model);
        return tui::run(agent, Arc::clone(&orchestra), model, cfg.goal_attempts);
    }

    let mut agent = app::build_agent(&orchestra, &model);
    println!(
        "{} · {} · {} · workspace {}\n{}",
        backend.label(),
        model,
        backend.url,
        workspace.root().display(),
        specs.summary()
    );
    if !models.is_empty() {
        println!("modelos: {}", models::catalog(&models));
    }
    if let Some(embedder) = &embedder {
        println!("RAG semántico: {}", embedder.label());
    }
    if cfg.reflect {
        println!("RSI acotada: activa (memoria versionada, sin tocar código)");
    }
    if let Some(loaded) = rules::load(workspace.root()) {
        println!("reglas de proyecto: {}", loaded.summary());
    }

    if cfg.telegram {
        return daemon::telegram_loop(&mut agent, workspace.root());
    }
    if cfg.voice {
        return daemon::voice_loop(&mut agent);
    }
    if cfg.webhook {
        return daemon::webhook_loop(&orchestra);
    }
    if let Some(goal_text) = &cfg.goal {
        let _goal_lock = DaemonLock::acquire(workspace.root())?;
        orchestra.goal.recover_interrupted()?;
        let answer = agent.pursue(goal_text, cfg.goal_attempts)?;
        println!("\n{answer}");
        return Ok(());
    }
    if !cfg.prompt.is_empty() {
        let answer = agent.run(&cfg.prompt.join(" "))?;
        println!("\n{answer}");
        if !cfg.interactive {
            return Ok(());
        }
        println!("\n— sigues en la sesión; /exit para salir —");
    }
    repl::run(&mut agent, &orchestra, &model, cfg.goal_attempts)
}
