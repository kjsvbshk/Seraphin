//! Motores de conversión de documentos de oficina a PDF: LibreOffice (Office/ODF/RTF/TXT/CSV →
//! PDF, lanzado como proceso aislado con perfil temporal por tarea) y Microsoft Office (por COM,
//! solo con licencia activa; también PDF → Word). Microsoft Office (COM, OSPP, Toolhelp) solo
//! existe en Windows: en otros sistemas este crate ofrece únicamente LibreOffice.

mod engine;
mod fonts;
#[cfg(windows)]
mod license;
mod locate;
#[cfg(windows)]
mod msoffice;
#[cfg(windows)]
mod proc;
mod profile;
#[cfg(windows)]
mod remote;
mod sniff;
mod soffice;

pub use engine::{DEFAULT_TIMEOUT, LibreOfficeEngine};
pub use fonts::{InstalledFonts, installed_fonts};
#[cfg(windows)]
pub use license::{
    LicenseProbe, OfficeLicense, SystemLicense, locate_office_root, office_license, parse_ospp,
};
pub use locate::{BUNDLED_SOFFICE_REL, SOFFICE_NAME, locate_soffice};
#[cfg(windows)]
pub use msoffice::{MsOfficeEngine, run_script_for_test};
pub use profile::write_profile;
pub use soffice::run_soffice;
