//! Firma con certificado no disponible en este sistema: misma API pública que en Windows, pero
//! toda operación devuelve [`ErrorCode::Unsupported`]. Ningún `Signer` llega a existir.

use std::convert::Infallible;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use sp_core::{ErrorCode, SpError, SpResult};

use crate::password::Password;
use crate::types::{KeyAlgorithm, PurposeNotice, ValidityNotice};

const NOT_AVAILABLE: &str = "La firma con certificado todavía no está disponible en este sistema.";

fn not_available() -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, NOT_AVAILABLE)
}

/// Certificado abierto. En este sistema no se puede construir: [`Signer::open`] siempre falla.
#[derive(Debug)]
pub struct Signer {
    never: Infallible,
}

// Mismo contrato que en Windows, donde `Signer` libera la clave al soltarse: quien lo usa puede
// soltarlo explícitamente (`drop(signer)`) sin que cambie según el sistema.
impl Drop for Signer {
    fn drop(&mut self) {
        match self.never {}
    }
}

impl Signer {
    /// # Errors
    /// Siempre [`ErrorCode::Unsupported`]: la firma con certificado no está disponible aquí.
    pub fn open(_pfx: &Path, password: Password) -> SpResult<Signer> {
        drop(password);
        Err(not_available())
    }

    pub fn subject_name(&self) -> String {
        match self.never {}
    }

    pub fn key_algorithm(&self) -> KeyAlgorithm {
        match self.never {}
    }

    pub fn validity_notice(&self) -> Option<ValidityNotice> {
        match self.never {}
    }

    pub fn purpose_notice(&self) -> Option<PurposeNotice> {
        match self.never {}
    }

    pub fn certificate_der(&self) -> &[u8] {
        match self.never {}
    }

    pub fn max_signature_len(&self) -> usize {
        match self.never {}
    }

    /// # Errors
    /// Inalcanzable: no existe ningún `Signer` en este sistema.
    pub fn sign_detached(&self, _digest_sha256: &[u8; 32]) -> SpResult<Vec<u8>> {
        match self.never {}
    }
}

/// # Errors
/// Siempre [`ErrorCode::Unsupported`] en este sistema.
pub fn sha256(_parts: &[&[u8]]) -> SpResult<[u8; 32]> {
    Err(not_available())
}

/// # Errors
/// Siempre [`ErrorCode::Unsupported`] en este sistema.
pub fn verify_detached(_cms: &[u8], _parts: &[&[u8]]) -> SpResult<Vec<u8>> {
    Err(not_available())
}

/// Ahora: segundos desde 1970 (UTC). Sin acceso aún a la zona horaria en este sistema, el
/// desfase es 0 (el mismo valor que en Windows cuando no se conoce la zona).
#[must_use]
pub fn signing_time() -> (u64, i16) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    (secs, 0)
}
