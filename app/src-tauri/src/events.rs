//! Reenvío de los eventos de la cola de tareas al frontend (`job://event`).

use sp_core::JobEvent;
use tokio::sync::broadcast::{Receiver, error::RecvError};

/// Nombre del evento Tauri que recibe el frontend.
pub const JOB_EVENT: &str = "job://event";

/// Registra un fallo de tarea: solo el código y el motor. Nunca rutas, nombres de archivo ni el
/// detalle técnico (puede contener rutas del usuario).
pub fn log_job_event(ev: &JobEvent) {
    if let JobEvent::Failed { error, .. } = ev {
        tracing::warn!(
            code = ?error.code,
            engine = error.engine.as_deref().unwrap_or("-"),
            "tarea fallida"
        );
    }
}

/// Lee el canal hasta que se cierra y entrega cada evento a `emit`.
/// Si el consumidor se retrasa (`Lagged`) lo registra y sigue leyendo.
pub async fn pump(mut rx: Receiver<JobEvent>, mut emit: impl FnMut(JobEvent)) {
    loop {
        match rx.recv().await {
            Ok(ev) => emit(ev),
            Err(RecvError::Lagged(n)) => {
                tracing::warn!(skipped = n, "eventos de tareas perdidos por retraso");
            }
            Err(RecvError::Closed) => break,
        }
    }
}
