//! Daemon persistente, agenda periódica y canales (Telegram, voz).

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};

use crate::agent::Agent;
use crate::daemon_lock::DaemonLock;
use crate::goals;
use crate::media;
use crate::memory;
use crate::models::Role;
use crate::orchestra::Orchestra;
use crate::scheduler::{self, Scheduler};

pub(crate) fn run(
    orchestra: &Arc<Orchestra>,
    mut scheduler: Scheduler,
    once: bool,
    initial_goal: Option<&str>,
    goal_attempts: usize,
) -> Result<()> {
    // Impide que dos procesos compitan por el mismo objetivo persistente.
    let _daemon_lock = DaemonLock::acquire(orchestra.workspace.root())?;
    orchestra.goal.recover_interrupted()?;
    if let Some(goal) = initial_goal {
        orchestra.goal.start(goal)?;
    }
    let worker_model = orchestra.model_for(Role::Worker);
    let has_active_goal = initial_goal.is_some() || orchestra.goal.active().is_some();
    if has_active_goal && worker_model.is_empty() {
        bail!(
            "no hay un modelo de chat instalado en {}; no se inicia el worker persistente",
            orchestra.backend().label()
        );
    }
    let mut goal_agent = if has_active_goal {
        Some(crate::app::build_agent(orchestra, &worker_model))
    } else {
        None
    };
    println!(
        "daemon · agenda {} · {} tarea(s) · objetivo persistente: {} · {} subagente(s) en paralelo",
        scheduler.path().display(),
        scheduler.tasks().len(),
        if goal_agent.is_some() {
            "activo/reanudable"
        } else {
            "sin objetivo activo"
        },
        orchestra.parallel
    );
    loop {
        let now = scheduler::now();

        // Si hay una misión raíz activa, el worker la continúa en lotes acotados.
        // Cada lote persiste sus ciclos; al reiniciar el daemon se reanuda desde disco.
        if let Some(active) = orchestra.goal.active()
            && active.status == goals::GoalStatus::Active
        {
            let agent =
                goal_agent.get_or_insert_with(|| crate::app::build_agent(orchestra, &worker_model));
            let started = Instant::now();
            let result = agent.pursue(&active.goal, goal_attempts);
            let body = match result {
                Ok(text) => format!(
                    "OBJETIVO · {:.1}s\n{text}\n",
                    started.elapsed().as_secs_f64()
                ),
                Err(err) => format!(
                    "OBJETIVO ERROR · {:.1}s\n{err:#}\n",
                    started.elapsed().as_secs_f64()
                ),
            };
            let dir = scheduler::runs_dir(orchestra.workspace.root());
            std::fs::create_dir_all(&dir)?;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("goal.log"))?;
            writeln!(file, "--- {} ---\n{body}", scheduler::now())?;
            crate::webhook::notify("goal_batch", &body);
            println!("{body}");
        }

        for task in scheduler.due(now) {
            println!(
                "▶ {} · {} · cada {}",
                task.id,
                memory::truncate(&task.goal, 90),
                scheduler::human_interval(task.every_secs)
            );
            let started = Instant::now();
            let result = orchestra.spawn(
                1,
                &task.role,
                &task.goal,
                "Tarea programada.",
                orchestra.root_mandate(),
            );
            let body = match result {
                Ok(text) => format!("OK ({:.1}s)\n{text}\n", started.elapsed().as_secs_f64()),
                Err(err) => format!("ERROR ({:.1}s)\n{err:#}\n", started.elapsed().as_secs_f64()),
            };
            let dir = scheduler::runs_dir(orchestra.workspace.root());
            std::fs::create_dir_all(&dir)?;
            let log = dir.join(format!("{}.log", task.id));
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log)?;
            let stamp = now / 60;
            write!(file, "--- {stamp} ---\n{body}")?;
            scheduler.mark_run(&task.id, now)?;
            crate::webhook::notify("schedule_task", &format!("{} · {}\n{body}", task.id, task.goal));
            println!("{body}");
        }
        if once {
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(20));
    }
}

pub(crate) fn webhook_loop(orchestra: &Arc<Orchestra>) -> Result<()> {
    let secret = crate::webhook::secret_from_env()?;
    crate::webhook::serve(orchestra, &crate::webhook::addr_from_env(), &secret)
}

pub(crate) fn telegram_loop(agent: &mut Agent, root: &Path) -> Result<()> {
    let token = media::telegram_token()?;
    let mut offset = media::telegram_offset(root);
    println!("Telegram: escuchando (offset {offset}). Ctrl-C para salir.");
    loop {
        match media::telegram_updates(&token, offset) {
            Ok(updates) => {
                for update in updates {
                    offset = update.update_id + 1;
                    media::telegram_save_offset(root, offset)?;
                    let (Some(chat), Some(text)) = (update.chat, update.text) else {
                        continue;
                    };
                    println!("📨 {chat}: {text}");
                    let reply = match agent.run(&text) {
                        Ok(reply) => reply,
                        Err(err) => format!("error: {err:#}"),
                    };
                    media::telegram_send(&token, chat, &reply)?;
                }
            }
            Err(err) => eprintln!("aviso Telegram: {err:#}"),
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

pub(crate) fn voice_loop(agent: &mut Agent) -> Result<()> {
    println!("Modo voz: habla cuando veas 🎤 (Ctrl-C para salir).");
    loop {
        print!("🎤 escuchando 6s… ");
        std::io::stdout().flush()?;
        let heard = match media::voice_listen(6) {
            Ok(text) => text,
            Err(err) => {
                eprintln!("\nvoz no disponible: {err:#}");
                return Ok(());
            }
        };
        if heard.trim().is_empty() {
            println!("(nada)");
            continue;
        }
        println!("\n🗣 {heard}");
        let reply = agent.run(&heard)?;
        println!("🤖 {reply}");
        if let Err(err) = media::voice_say(&reply) {
            eprintln!("(no se pudo hablar: {err:#})");
        }
    }
}
