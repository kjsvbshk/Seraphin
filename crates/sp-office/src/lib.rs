//! Motores de conversión de documentos de oficina a PDF: LibreOffice (Office/ODF/RTF/TXT/CSV →
//! PDF, lanzado como proceso aislado con perfil temporal por tarea) y Microsoft Office (por COM,
//! solo con licencia activa; también PDF → Word).

mod engine;
mod license;
mod locate;
mod msoffice;
mod proc;
mod profile;
mod remote;
mod sniff;
mod soffice;

pub use engine::{DEFAULT_TIMEOUT, LibreOfficeEngine};
pub use license::{
    LicenseProbe, OfficeLicense, SystemLicense, locate_office_root, office_license, parse_ospp,
};
pub use locate::locate_soffice;
pub use msoffice::{MsOfficeEngine, run_script_for_test};
pub use profile::write_profile;
pub use soffice::run_soffice;
