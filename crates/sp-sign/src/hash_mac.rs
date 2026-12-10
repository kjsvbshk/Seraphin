//! SHA-256 con RustCrypto (macOS).

use sha2::{Digest, Sha256};
use sp_core::SpResult;

/// SHA-256 de la concatenación de `parts` (p. ej. los dos tramos del `/ByteRange`).
///
/// # Errors
/// Nunca falla en macOS; devuelve `SpResult` para tener la misma firma que en Windows.
#[allow(clippy::unnecessary_wraps)]
pub fn sha256(parts: &[&[u8]]) -> SpResult<[u8; 32]> {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    Ok(hasher.finalize().into())
}
