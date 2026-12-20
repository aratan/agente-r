//! Límites fijos del proceso y mandato acotado que se reparte entre ramas.

use std::time::Duration;

/// Límites de la orquestación, fijados en el arranque.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_depth: usize,
    pub max_agents: usize,
    pub steps: usize,
    pub reflect: bool,
    /// Contexto asumido por inferencia: dimensiona la KV cache y, con ella,
    /// cuántos subagentes caben a la vez.
    pub context_tokens: usize,
}

/// Tope de espera para conseguir hueco de ejecución.
pub(super) const SLOT_WAIT: Duration = Duration::from_secs(900);

/// Permiso acotado para trabajar: cuántos agentes y cuántos pasos puede gastar
/// este subárbol.
///
/// Se reparte del padre al hijo, así una rama desbocada no se come el árbol
/// entero. El tope global (`Limits::max_agents`) sigue siendo el límite duro de
/// todo el proceso; el mandato añade aislamiento entre ramas hermanas.
#[derive(Debug, Clone, Copy)]
pub struct Mandate {
    pub agents: usize,
    pub steps: usize,
}

impl Mandate {
    /// Lo que recibe un hijo: la mitad de lo que tiene el padre, con suelo para
    /// que aún pueda pensar, actuar y responder.
    pub fn split(self) -> Self {
        self.share(1)
    }

    /// Reparte el mandato entre `parts` hijos: a cada uno la mitad de su parte
    /// justa, para que ninguno pueda quedarse con todo el subárbol.
    pub fn share(self, parts: usize) -> Self {
        let parts = parts.max(1);
        Self {
            agents: (self.agents / (parts * 2)).max(1),
            steps: (self.steps / 2).max(3),
        }
    }
}
