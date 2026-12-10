//! Firma CMS desacoplada (PAdES B-B) con el certificado `.pfx` del usuario.
//!
//! En Windows la firma usa la API criptográfica del sistema (CNG); en macOS, crates Rust puros
//! (RustCrypto). En otros sistemas la API pública es la misma, pero [`available`] es `false` y
//! las operaciones devuelven [`sp_core::ErrorCode::Unsupported`]: la interfaz no ofrece la
//! herramienta. El CMS (DER a mano), la lectura del certificado y los tipos son comunes.

mod password;
mod types;

// Comunes a Windows y macOS: lectura del certificado y codificación del CMS.
#[cfg(any(windows, target_os = "macos"))]
mod cert;
#[cfg(any(windows, target_os = "macos"))]
mod cms;
#[cfg(any(windows, target_os = "macos"))]
mod der;

// Por sistema: resumen, apertura del `.pfx`/firma y verificación.
#[cfg(windows)]
mod hash;
#[cfg(target_os = "macos")]
#[path = "hash_mac.rs"]
mod hash;
#[cfg(windows)]
mod pfx;
#[cfg(target_os = "macos")]
#[path = "pfx_mac.rs"]
mod pfx;
#[cfg(windows)]
mod verify;
#[cfg(target_os = "macos")]
#[path = "verify_mac.rs"]
mod verify;

#[cfg(not(any(windows, target_os = "macos")))]
mod unsupported;

pub use password::Password;
pub use types::{KeyAlgorithm, PurposeNotice, ValidityNotice};

#[cfg(any(windows, target_os = "macos"))]
pub use hash::sha256;
#[cfg(any(windows, target_os = "macos"))]
pub use pfx::Signer;
#[cfg(any(windows, target_os = "macos"))]
pub use verify::{signing_time, verify_detached};

#[cfg(not(any(windows, target_os = "macos")))]
pub use unsupported::{Signer, sha256, signing_time, verify_detached};

/// ¿Se puede firmar con certificado en este sistema? `true` en Windows y macOS.
#[must_use]
pub const fn available() -> bool {
    cfg!(any(windows, target_os = "macos"))
}
