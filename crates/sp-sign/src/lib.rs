//! Firma CMS desacoplada (PAdES B-B) con el certificado `.pfx` del usuario.
//!
//! De momento la firma usa la API criptográfica de Windows (CNG). En otros sistemas la API
//! pública es la misma, pero [`available`] es `false` y las operaciones devuelven
//! [`sp_core::ErrorCode::Unsupported`]: la interfaz no ofrece la herramienta.

mod password;
mod types;

#[cfg(windows)]
mod cert;
#[cfg(windows)]
mod cms;
#[cfg(windows)]
mod der;
#[cfg(windows)]
mod hash;
#[cfg(windows)]
mod pfx;
#[cfg(windows)]
mod verify;

#[cfg(not(windows))]
mod unsupported;

pub use password::Password;
pub use types::{KeyAlgorithm, PurposeNotice, ValidityNotice};

#[cfg(windows)]
pub use hash::sha256;
#[cfg(windows)]
pub use pfx::Signer;
#[cfg(windows)]
pub use verify::{signing_time, verify_detached};

#[cfg(not(windows))]
pub use unsupported::{Signer, sha256, signing_time, verify_detached};

/// ¿Se puede firmar con certificado en este sistema? `false` fuera de Windows (por ahora).
#[must_use]
pub const fn available() -> bool {
    cfg!(windows)
}
