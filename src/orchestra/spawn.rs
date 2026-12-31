//! Reparto de trabajo: crear un subagente, ejecutarlo y devolver su respuesta.

use std::sync::Arc;
use std::time::Instant;

use anyhow::{Result, bail};

use crate::agent::{Agent, AgentOptions};
use crate::agents::AgentDef;
use crate::models::Role;
use crate::tools::ToolRegistry;

use super::limits::SLOT_WAIT;
use super::{Mandate, Orchestra};

impl Orchestra {
    /// Reparte trabajo: crea un subagente, lo ejecuta y devuelve su respuesta.
    pub fn spawn(
        self: &Arc<Self>,
        depth: usize,
        role_name: &str,
        goal: &str,
        context: &str,
        mandate: Mandate,
    ) -> Result<String> {
        if goal.trim().is_empty() {
            bail!("el objetivo del subagente está vacío");
        }
        if depth > self.limits.max_depth {
            bail!(
                "profundidad máxima {} alcanzada; resuelve esta parte tú mismo",
                self.limits.max_depth
            );
        }
        if mandate.agents == 0 {
            bail!(
                "el mandato de este subárbol no permite más subagentes; resuelve esta parte tú mismo"
            );
        }

        let def = crate::agents::load_one(self.workspace.root(), role_name);
        let role = match &def {
            Some(agent) => agent.role,
            None => Role::parse(role_name).unwrap_or(Role::Worker),
        };
        let label = def
            .as_ref()
            .map(|agent| agent.name.clone())
            .unwrap_or_else(|| {
                let name = role_name.trim();
                if name.is_empty() {
                    "worker".to_string()
                } else {
                    name.to_string()
                }
            });
        let model = self.model_for(role);
        if model.is_empty() {
            bail!(
                "no hay modelos instalados en el backend {}",
                self.backend().label()
            );
        }
        let slots = self.slots_for(&model);

        // Ciclo de vida visible: pendiente → en_curso → terminada/fallida.
        let task = self.signals.assign(&label, goal);
        let _slot = match self.reserve(slots, SLOT_WAIT) {
            Ok(slot) => slot,
            Err(err) => {
                self.signals.fail(&task, &label, &format!("{err:#}"));
                return Err(err);
            }
        };
        self.signals.start(&task, &label);
        let started = Instant::now();
        let result = self.run_agent(depth, role, &model, goal, context, mandate, def.as_ref());
        match &result {
            Ok(out) => self.signals.finish(&task, &label, out),
            Err(err) => self.signals.fail(&task, &label, &format!("{err:#}")),
        }
        match &result {
            Ok(_) => eprintln!(
                "  ✓ nivel {depth} ({role_name}) · {:.1}s",
                started.elapsed().as_secs_f64()
            ),
            Err(err) => eprintln!("  ✗ nivel {depth} ({role_name}): {err:#}"),
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn run_agent(
        self: &Arc<Self>,
        depth: usize,
        role: Role,
        model: &str,
        goal: &str,
        context: &str,
        mandate: Mandate,
        def: Option<&AgentDef>,
    ) -> Result<String> {
        let label = match def {
            Some(agent) => format!("{} ({})", agent.name, role.as_str()),
            None => role.as_str().to_string(),
        };
        eprintln!(
            "  ↳ nivel {depth} · rol {label} · modelo {model} · {} agente(s) libres",
            self.agents_left()
        );

        let tools = Arc::new(ToolRegistry::for_role(self, depth, role, mandate, def));
        let mut agent = Agent::new(
            self.backend().provider(model),
            tools,
            self.system_prompt(depth, role, mandate, def),
            AgentOptions {
                memory: Some(self.memory.clone()),
                embedder: self.embedder.clone(),
                reflect: self.limits.reflect,
                reflect_tools: Some(Arc::new(ToolRegistry::memory_only(self))),
                goal: Some(self.goal.clone()),
                rules: crate::rules::load(self.workspace.root()).map(|rules| rules.block),
                signals: Some(self.signals.clone()),
                depth,
                max_steps: mandate.steps.min(self.limits.steps).max(1),
            },
        );

        let input = if context.trim().is_empty() {
            goal.to_string()
        } else {
            format!(
                "Contexto del padre:\n{}\n\nObjetivo:\n{goal}",
                context.trim()
            )
        };
        agent.run(&input)
    }
}
