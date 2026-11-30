//! Firma CMS desacoplada (PAdES B-B) con el certificado `.pfx` del usuario.

mod cert;
mod cms;
mod der;
mod hash;
mod password;
mod pfx;
mod verify;

pub use hash::sha256;
pub use password::Password;
pub use pfx::{KeyAlgorithm, PurposeNotice, Signer, ValidityNotice};
pub use verify::{signing_time, verify_detached};
