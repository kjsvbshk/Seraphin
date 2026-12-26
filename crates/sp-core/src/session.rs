//! Historial local de una sesión. El adaptador conserva una sesión por documento y
//! verifica la ventana propietaria antes de operar. Los recursos de cada revisión
//! pertenecen a Rust y no se serializan. Ningún método realiza trabajo de motor.

pub mod document;

use crate::{ErrorCode, SpError, SpResult};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SessionId(Uuid);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RevisionId(Uuid);

/// No se recibe por IPC. Distingue también dos intentos de la misma revisión.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attempt {
    session: SessionId,
    base: RevisionId,
    token: Uuid,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct SessionStatus {
    pub session: SessionId,
    pub revision: RevisionId,
    pub busy: bool,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

struct Revision<T> {
    id: RevisionId,
    resource: Arc<T>,
}

impl<T> Revision<T> {
    fn new(resource: T) -> Self {
        Self {
            id: RevisionId(Uuid::new_v4()),
            resource: Arc::new(resource),
        }
    }
}

/// Un lector del visor puede sobrevivir a un cambio de página o de revisión.
/// El recurso anterior se libera al salir del historial y soltar el último lector.
pub struct Session<T> {
    id: SessionId,
    current: Revision<T>,
    saved: RevisionId,
    past: VecDeque<Revision<T>>,
    future: Vec<Revision<T>>,
    active: Option<Attempt>,
    limit: usize,
}

fn stale() -> SpError {
    SpError::with_user_detail(
        ErrorCode::Unsupported,
        "El documento ha cambiado. Vuelve a intentarlo con la versión actual.",
    )
}

impl<T> Session<T> {
    pub fn new(original: T, history_limit: usize) -> Self {
        let current = Revision::new(original);
        Self {
            id: SessionId(Uuid::new_v4()),
            saved: current.id,
            current,
            past: VecDeque::new(),
            future: Vec::new(),
            active: None,
            limit: history_limit,
        }
    }

    pub fn status(&self) -> SessionStatus {
        let busy = self.active.is_some();
        SessionStatus {
            session: self.id,
            revision: self.current.id,
            busy,
            dirty: self.current.id != self.saved,
            can_undo: !busy && !self.past.is_empty(),
            can_redo: !busy && !self.future.is_empty(),
        }
    }

    pub fn read(&self, expected: RevisionId) -> SpResult<Arc<T>> {
        self.check_revision(expected)?;
        Ok(Arc::clone(&self.current.resource))
    }

    fn check_revision(&self, expected: RevisionId) -> SpResult<()> {
        if self.current.id != expected {
            return Err(stale());
        }
        Ok(())
    }

    fn check_idle(&self, expected: RevisionId) -> SpResult<()> {
        self.check_revision(expected)?;
        if self.active.is_some() {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                "Hay una tarea en curso para este documento.",
            ));
        }
        Ok(())
    }

    /// Reservar, soltar el bloqueo de la sesión y ejecutar sobre la lectura estable.
    pub fn begin(&mut self, expected: RevisionId) -> SpResult<Attempt> {
        self.check_idle(expected)?;
        let attempt = Attempt {
            session: self.id,
            base: expected,
            token: Uuid::new_v4(),
        };
        self.active = Some(attempt);
        Ok(attempt)
    }

    /// También se llama tras un fallo o cancelación. Un evento tardío nunca
    /// libera la reserva del intento que lo sustituyó.
    pub fn abort(&mut self, attempt: Attempt) -> SpResult<()> {
        if self.active != Some(attempt) {
            return Err(stale());
        }
        self.active = None;
        Ok(())
    }

    /// Solo después de validar el candidato. Al llegar al límite se exige una
    /// decisión explícita antes de perder historial.
    pub fn commit(&mut self, attempt: Attempt, candidate: T, allow_eviction: bool) -> SpResult<()> {
        self.abort(attempt)?;
        if self.past.len() == self.limit && !allow_eviction {
            return Err(SpError::with_user_detail(
                ErrorCode::TooLarge,
                "Para continuar hay que descartar el cambio más antiguo del historial.",
            ));
        }
        let prior = std::mem::replace(&mut self.current, Revision::new(candidate));
        self.future.clear();
        self.past.push_back(prior);
        if self.past.len() > self.limit {
            self.past.pop_front();
        }
        Ok(())
    }

    /// Confirmar únicamente después de verificar la salida publicada.
    pub fn delivered(&mut self, attempt: Attempt) -> SpResult<()> {
        self.abort(attempt)?;
        self.saved = self.current.id;
        Ok(())
    }

    pub fn undo(&mut self, expected: RevisionId) -> SpResult<()> {
        self.check_idle(expected)?;
        let prior = self.past.pop_back().ok_or_else(stale)?;
        self.future
            .push(std::mem::replace(&mut self.current, prior));
        Ok(())
    }

    pub fn redo(&mut self, expected: RevisionId) -> SpResult<()> {
        self.check_idle(expected)?;
        let next = self.future.pop().ok_or_else(stale)?;
        self.past
            .push_back(std::mem::replace(&mut self.current, next));
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_late_job_cannot_replace_another_attempt_or_another_session() {
        let mut a = Session::new("a", 20);
        let mut b = Session::new("b", 20);
        let base = a.status().revision;
        let first = a.begin(base).unwrap();
        assert!(a.begin(base).is_err());
        assert!(a.undo(base).is_err());
        assert_eq!(*a.read(base).unwrap(), "a");
        a.abort(first).unwrap();
        let second = a.begin(base).unwrap();
        assert!(a.commit(first, "late", false).is_err());
        assert!(b.commit(second, "wrong", false).is_err());
        assert!(a.status().busy);
        a.commit(second, "edited", false).unwrap();
        assert!(a.read(base).is_err());
        assert!(!b.status().dirty);
    }

    #[test]
    fn delivery_and_history_follow_the_exact_revision() {
        let mut session = Session::new(0, 30);
        for n in 1..=21 {
            let job = session.begin(session.status().revision).unwrap();
            session.commit(job, n, false).unwrap();
        }
        let edited = session.status().revision;
        let failed = session.begin(edited).unwrap();
        session.abort(failed).unwrap();
        assert!(session.status().dirty);
        let retry = session.begin(edited).unwrap();
        session.delivered(retry).unwrap();
        assert!(!session.status().dirty);
        session.undo(edited).unwrap();
        assert!(session.status().dirty);
        session.redo(session.status().revision).unwrap();
        assert!(!session.status().dirty);
        session.undo(edited).unwrap();
        let branch = session.begin(session.status().revision).unwrap();
        session.commit(branch, 22, false).unwrap();
        assert!(!session.status().can_redo);
    }

    #[test]
    fn quota_preserves_the_last_valid_document_and_outstanding_readers() {
        let mut session = Session::new(0, 1);
        let base = session.status().revision;
        let viewer = session.read(base).unwrap();
        let job = session.begin(base).unwrap();
        session.commit(job, 1, false).unwrap();
        let edited = session.status().revision;
        let job = session.begin(edited).unwrap();
        assert!(session.commit(job, 2, false).is_err());
        assert_eq!(*session.read(edited).unwrap(), 1);
        let retry = session.begin(edited).unwrap();
        session.commit(retry, 2, true).unwrap();
        assert_eq!(*viewer, 0);
        session.undo(session.status().revision).unwrap();
        assert_eq!(session.status().revision, edited);
        assert!(!session.status().can_undo);
    }
}
