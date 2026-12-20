//! Reserva de huecos de ejecución y presupuesto global.
//!
//! El hueco se libera al salir del ámbito, incluso si el subagente entra en
//! pánico: sin eso, un pánico lo dejaba ocupado para siempre y con un solo
//! slot la orquestación se colgaba 15 minutos en la siguiente delegación.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};

use super::Orchestra;

pub(super) struct SlotGuard<'a> {
    pub(super) orch: &'a Orchestra,
}

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        self.orch.running.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Orchestra {
    /// Reserva presupuesto global y hueco de ejecución a la vez.
    ///
    /// Si no hay hueco, la unidad de presupuesto se devuelve: esperar no debe
    /// gastar agentes. Antes se descontaba y se perdía al agotar la espera.
    pub(super) fn reserve(&self, slots: usize, wait: Duration) -> Result<SlotGuard<'_>> {
        if self
            .budget
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |v| v.checked_sub(1))
            .is_err()
        {
            bail!(
                "presupuesto de subagentes agotado (máx {}); termina con lo que tengas",
                self.limits.max_agents
            );
        }
        match self.acquire_slot(slots.max(1), wait) {
            Ok(()) => Ok(SlotGuard { orch: self }),
            Err(err) => {
                self.budget.fetch_add(1, Ordering::SeqCst);
                Err(err)
            }
        }
    }

    /// Espera a que haya hueco de los que caben ahora mismo.
    pub(super) fn acquire_slot(&self, slots: usize, wait: Duration) -> Result<()> {
        let start = Instant::now();
        loop {
            let current = self.running.load(Ordering::SeqCst);
            if current < slots
                && self
                    .running
                    .compare_exchange(current, current + 1, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
            {
                return Ok(());
            }
            if start.elapsed() > wait {
                bail!(
                    "sin hueco de ejecución tras {}s (¿otro agente atascado?)",
                    wait.as_secs()
                );
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
