use crate::error::{ErrorCode, SpError, SpResult};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Señal de cancelación compartida entre clones.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// `Err(Cancelled)` si ya se canceló.
    pub fn check(&self) -> SpResult<()> {
        if self.is_cancelled() {
            Err(SpError::new(ErrorCode::Cancelled))
        } else {
            Ok(())
        }
    }
}
