//! La comprobación del resultado antes de entregarlo.

use std::path::Path;

use sp_core::{ErrorCode, SpError, SpResult};
use sp_organize::path_text;

use crate::inspect::{Encryption, encryption, opens_without_password, page_count};
use crate::job::Job;

/// Cómo tiene que haber quedado la copia.
pub(crate) struct Expected {
    /// Con qué se abre.
    pub password: Option<String>,
    pub encrypted: bool,
    /// No se abre sin contraseña.
    pub needs_password: bool,
    /// Además, el mismo cifrado y permisos que este.
    pub same_as: Option<Encryption>,
}

/// # Errors
/// `InvalidOutput` si `out` no tiene `pages` páginas o su protección no es la esperada;
/// `Cancelled`, `Timeout`, `Io`, `TooLarge` y `EngineUnavailable`.
pub(crate) fn check(job: &Job<'_>, out: &Path, pages: u32, expected: &Expected) -> SpResult<()> {
    let out = path_text(out)?;
    let password = expected.password.as_deref();
    let matches = || -> SpResult<bool> {
        let found = encryption(job.qpdf, out, password, job.ctx)?;
        Ok(page_count(job.qpdf, out, password, job.ctx)?.0 == pages
            && found.encrypted == expected.encrypted
            && expected
                .same_as
                .as_ref()
                .is_none_or(|original| found.same_protection(original))
            && opens_without_password(job.qpdf, out, job.ctx)? != expected.needs_password)
    };
    verdict(matches())
}

/// Lo que impide comprobar se dice tal cual; el resto es que la copia no vale.
fn verdict(found: SpResult<bool>) -> SpResult<()> {
    match found {
        Ok(true) => Ok(()),
        Err(e)
            if matches!(
                e.code,
                ErrorCode::Cancelled
                    | ErrorCode::Timeout
                    | ErrorCode::Io
                    | ErrorCode::TooLarge
                    | ErrorCode::EngineUnavailable
            ) =>
        {
            Err(e)
        }
        _ => Err(SpError::with_detail(
            ErrorCode::InvalidOutput,
            "la copia no tiene las páginas o la protección esperadas",
        )),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_wrong_copy_is_an_invalid_output() {
        for code in [
            ErrorCode::Cancelled,
            ErrorCode::Timeout,
            ErrorCode::Io,
            ErrorCode::TooLarge,
            ErrorCode::EngineUnavailable,
        ] {
            assert_eq!(verdict(Err(SpError::new(code))).unwrap_err().code, code);
        }
        for found in [Ok(false), Err(SpError::new(ErrorCode::Password))] {
            assert_eq!(verdict(found).unwrap_err().code, ErrorCode::InvalidOutput);
        }
        assert!(verdict(Ok(true)).is_ok());
    }
}
