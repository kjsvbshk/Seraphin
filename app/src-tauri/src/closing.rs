//! Cerrar la ventana con cambios sin aplicar en una pantalla del editor.
//!
//! La interfaz avisa aquí de si los hay (`set_unsaved_changes`). Sin cambios, cerrar no pasa por
//! la interfaz: la ventana se cierra en el acto y `RunEvent::Exit` limpia como siempre. Con
//! cambios, el cierre se detiene y se emite [`CLOSE_EVENT`]; la interfaz responde enseguida
//! (`set_unsaved_changes` otra vez), pregunta con su propio diálogo y, si el usuario descarta,
//! llama a `close_discarding_changes`, que cierra por el mismo camino que el botón de la ventana.
//! Si la página no responde (colgada o caída), el siguiente intento pasado [`ANSWER_WAIT`] cierra:
//! nunca queda una ventana que no se deja cerrar. Sin permisos de ventana (`core:window:*`) para
//! la interfaz.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, Runtime, State, Window, WindowEvent};

/// Se pidió cerrar la ventana principal con cambios sin aplicar.
pub const CLOSE_EVENT: &str = "app://close-requested";
/// La única ventana que pregunta.
const MAIN: &str = "main";
/// Lo que se espera a que la página responda a un cierre detenido; después, cerrar no se detiene.
pub const ANSWER_WAIT: Duration = Duration::from_secs(3);

/// Si la pantalla a la vista tiene cambios sin aplicar, y desde cuándo espera respuesta un cierre
/// detenido.
#[derive(Debug, Default)]
pub struct UnsavedChanges {
    unsaved: AtomicBool,
    waiting_since: Mutex<Option<Instant>>,
}

impl UnsavedChanges {
    pub fn set(&self, unsaved: bool) {
        self.unsaved.store(unsaved, Ordering::SeqCst);
    }

    #[must_use]
    pub fn get(&self) -> bool {
        self.unsaved.load(Ordering::SeqCst)
    }

    /// La página respondió: está viva.
    pub fn answered(&self) {
        *self
            .waiting_since
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// `true` si cerrar la ventana `label` en `now` tiene que esperar a que el usuario confirme.
    /// Un cierre detenido sin respuesta de la página durante [`ANSWER_WAIT`] deja pasar el
    /// siguiente.
    #[must_use]
    pub fn holds(&self, label: &str, now: Instant) -> bool {
        if label != MAIN || !self.get() {
            return false;
        }
        let mut waiting = self
            .waiting_since
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match *waiting {
            Some(since) if now.saturating_duration_since(since) >= ANSWER_WAIT => {
                *waiting = None;
                false
            }
            Some(_) => true,
            None => {
                *waiting = Some(now);
                true
            }
        }
    }
}

/// Para `Builder::on_window_event`.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    let holds = window
        .try_state::<UnsavedChanges>()
        .is_some_and(|state| state.holds(window.label(), Instant::now()));
    // Si la interfaz no puede enterarse, se cierra: nunca una ventana que no se deja cerrar.
    if holds && window.emit(CLOSE_EVENT, ()).is_ok() {
        api.prevent_close();
    }
}

/// La pantalla a la vista tiene (o ya no tiene) cambios sin aplicar. También es la respuesta a
/// [`CLOSE_EVENT`].
#[tauri::command]
pub fn set_unsaved_changes(state: State<'_, UnsavedChanges>, unsaved: bool) {
    state.answered();
    state.set(unsaved);
}

/// El usuario confirmó que se pierden los cambios: cierra la ventana como su botón de cerrar.
#[tauri::command]
pub fn close_discarding_changes<R: Runtime>(
    window: Window<R>,
    state: State<'_, UnsavedChanges>,
) -> Result<(), sp_core::SpError> {
    state.answered();
    state.set(false);
    window
        .close()
        .map_err(|e| sp_core::SpError::with_detail(sp_core::ErrorCode::Io, e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_main_window_with_changes_waits() {
        let state = UnsavedChanges::default();
        let now = Instant::now();
        assert!(!state.holds(MAIN, now));
        state.set(true);
        assert!(state.holds(MAIN, now));
        state.answered();
        assert!(!state.holds("print-1", now));
        state.set(false);
        assert!(!state.holds(MAIN, now));
    }

    #[test]
    fn a_page_that_never_answers_cannot_keep_the_window_open() {
        let state = UnsavedChanges::default();
        state.set(true);
        let first = Instant::now();
        assert!(state.holds(MAIN, first));
        // Sin respuesta: un segundo intento muy seguido aún espera (la página puede ir lenta)…
        assert!(state.holds(MAIN, first + Duration::from_millis(500)));
        // …pasado el margen, se cierra.
        assert!(!state.holds(MAIN, first + ANSWER_WAIT));
    }

    #[test]
    fn a_page_that_answers_keeps_asking() {
        let state = UnsavedChanges::default();
        state.set(true);
        let first = Instant::now();
        assert!(state.holds(MAIN, first));
        // La página respondió (abrió su diálogo): otro intento mucho después vuelve a preguntar.
        state.answered();
        assert!(state.holds(MAIN, first + ANSWER_WAIT * 10));
        // Y si esta vez no responde, el siguiente pasa.
        assert!(!state.holds(MAIN, first + ANSWER_WAIT * 11));
    }
}
