//! Bloque de estado que imprime `/info`.

use std::sync::Arc;

use crate::goals;
use crate::memory;
use crate::models::{Downloads, MAX_DOWNLOADS, Role};
use crate::orchestra::Orchestra;
use crate::scheduler::{self, Scheduler};

pub(crate) fn block(orchestra: &Arc<Orchestra>) -> String {
    let mut out = String::new();
    out.push_str(&format!("Hardware: {}\n", orchestra.specs.summary()));
    if let Some(goal) = orchestra.goal.active() {
        out.push_str(&format!(
            "Objetivo: {} · {} · {} ciclos registrados\n",
            goal.id,
            match goal.status {
                goals::GoalStatus::Active => "activo",
                goals::GoalStatus::Paused => "pausado por estancamiento",
                goals::GoalStatus::Completed => "completado",
            },
            goal.attempt_count
        ));
        out.push_str(&format!("  {}\n", memory::truncate(&goal.goal, 180)));
        if let Some(reason) = &goal.pause_reason {
            out.push_str(&format!(
                "  Motivo de pausa: {}\n",
                memory::truncate(reason, 160)
            ));
        }
        let pending = goal
            .tasks
            .iter()
            .filter(|task| task.status == goals::TaskStatus::Pending)
            .count();
        let in_progress = goal
            .tasks
            .iter()
            .filter(|task| task.status == goals::TaskStatus::InProgress)
            .count();
        let completed = goal
            .tasks
            .iter()
            .filter(|task| task.status == goals::TaskStatus::Completed)
            .count();
        let verified = goal.tasks.iter().filter(|task| task.verified).count();
        let unknown_ops = goal
            .operations
            .iter()
            .filter(|op| op.status == goals::OperationStatus::Unknown)
            .count();
        let started_ops = goal
            .operations
            .iter()
            .filter(|op| op.status == goals::OperationStatus::Started)
            .count();
        out.push_str(&format!(
            "  Plan: {} tareas · {} pendientes · {} en curso · {} completadas · {} verificadas\n",
            goal.tasks.len(),
            pending,
            in_progress,
            completed,
            verified
        ));
        out.push_str(&format!(
            "  Journal: {} operaciones · {} resultado desconocido · {} en ejecución\n",
            goal.operations.len(),
            unknown_ops,
            started_ops
        ));
    }
    let backend = orchestra.backend();
    out.push_str(&format!("Backend: {} · {}\n", backend.label(), backend.url));
    out.push_str("Modelos instalados:\n");
    let catalog = orchestra.models();
    for model in &catalog {
        let kind = if model.is_embedding() {
            "embeddings"
        } else {
            "chat"
        };
        // llama-swap y PolyStrata no publican tamaño: mejor omitirlo que
        // anunciar `0.0B, 0.00 GB` de un modelo de 35B.
        let mut size = Vec::new();
        if model.params_b > 0.0 {
            size.push(format!("{:.1}B", model.params_b));
        }
        if model.size_gb > 0.0 {
            size.push(format!("{:.2} GB", model.size_gb));
        }
        let size = if size.is_empty() {
            String::new()
        } else {
            format!("{}, ", size.join(", "))
        };
        out.push_str(&format!("  - {} ({size}{kind})\n", model.id));
    }
    for role in [Role::Planner, Role::Worker, Role::Coder, Role::Fast] {
        out.push_str(&format!(
            "  {} → {}\n",
            role.as_str(),
            orchestra.model_for(role)
        ));
    }
    let modelo_worker = orchestra.model_for(Role::Worker);
    out.push_str(&format!(
        "Subagentes: {} hueco(s) ahora para {modelo_worker} con {}k de contexto \
         (tope estático {}), {} por sesión, profundidad {}\n",
        orchestra.slots_for(&modelo_worker),
        orchestra.limits.context_tokens / 1024,
        orchestra.parallel,
        orchestra.limits.max_agents,
        orchestra.limits.max_depth
    ));
    if let Some(embedder) = &orchestra.embedder {
        out.push_str(&format!("Embeddings: {}\n", embedder.label()));
    }
    if let Ok(memory) = orchestra.memory.lock() {
        out.push_str(&format!(
            "Memoria: {} recuerdos · {} versiones archivadas · {}\n",
            memory.len(),
            memory.superseded_count(),
            memory.path().display()
        ));
    }
    if let Ok(sched) = Scheduler::open(scheduler::schedule_path(orchestra.workspace.root())) {
        out.push_str(&format!("Agenda: {} tarea(s)\n", sched.tasks().len()));
        for task in sched.tasks() {
            out.push_str(&format!(
                "  - {} cada {} ({} ejec.): {}\n",
                task.id,
                scheduler::human_interval(task.every_secs),
                task.runs,
                task.goal
            ));
        }
    }
    if let Ok(downloads) = Downloads::open(orchestra.downloads.clone()) {
        out.push_str(&format!(
            "Descargas de modelos: {}/{} (quedan {}) {:?}\n",
            downloads.used(),
            MAX_DOWNLOADS,
            downloads.remaining(),
            downloads.pulled()
        ));
    }
    out
}
