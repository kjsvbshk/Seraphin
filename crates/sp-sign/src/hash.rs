//! SHA-256 con CNG (BCrypt).

use sp_core::{ErrorCode, SpError, SpResult};
use windows::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash,
    BCryptFinishHash, BCryptHashData,
};

/// Libera el objeto de resumen al salir, también en los caminos de error.
struct HashGuard(BCRYPT_HASH_HANDLE);

impl Drop for HashGuard {
    fn drop(&mut self) {
        // SAFETY: el handle lo creó `BCryptCreateHash` y se destruye una sola vez.
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}

fn check(status: windows::Win32::Foundation::NTSTATUS, what: &str) -> SpResult<()> {
    if status.is_ok() {
        Ok(())
    } else {
        Err(SpError::with_detail(
            ErrorCode::EngineFailed,
            format!("{what}: {:#010x}", status.0),
        ))
    }
}

/// SHA-256 de la concatenación de `parts` (p. ej. los dos tramos del `/ByteRange`).
///
/// # Errors
/// [`ErrorCode::EngineFailed`] si CNG falla (no debería ocurrir).
pub fn sha256(parts: &[&[u8]]) -> SpResult<[u8; 32]> {
    let mut handle = BCRYPT_HASH_HANDLE::default();
    // SAFETY: pseudo-handle de algoritmo del sistema; CNG reserva el objeto de resumen.
    check(
        unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut handle, None, None, 0) },
        "BCryptCreateHash",
    )?;
    let guard = HashGuard(handle);
    for part in parts {
        // BCryptHashData toma la longitud en u32: trocear por si una parte es enorme.
        for chunk in part.chunks(1 << 30) {
            // SAFETY: `chunk` es válido durante la llamada.
            check(
                unsafe { BCryptHashData(guard.0, chunk, 0) },
                "BCryptHashData",
            )?;
        }
    }
    let mut out = [0u8; 32];
    // SAFETY: `out` tiene la longitud exacta de un SHA-256.
    check(
        unsafe { BCryptFinishHash(guard.0, &mut out, 0) },
        "BCryptFinishHash",
    )?;
    Ok(out)
}
