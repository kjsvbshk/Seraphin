use sp_core::{ErrorCode, SpError, SpResult};
use sp_pdf::PdfService;
use std::fs::File;
use std::path::{Path, PathBuf};

/// Qué se espera de la salida de una conversión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    /// PDF(s); con `Some(n)` cada uno debe tener exactamente `n` páginas.
    PdfPages(Option<usize>),
    /// Contenedor OOXML (ZIP con `[Content_Types].xml`).
    Ooxml,
    /// Contenedor ZIP con entrada `mimetype` no vacía (ODF: odt/ods/odp; también EPUB).
    Odf,
    /// Exactamente `n` archivos no vacíos.
    Images(usize),
    /// Al menos un archivo, todos no vacíos (formatos de texto sin estructura que comprobar).
    NonEmpty,
}

/// Acceso a PDF que necesita el validador (el servicio real vive en un hilo propio).
pub trait PdfInspector: Send + Sync {
    fn page_count(&self, path: &Path) -> SpResult<usize>;
}

impl PdfInspector for PdfService {
    fn page_count(&self, path: &Path) -> SpResult<usize> {
        Ok(self.open(path, None)?.page_count())
    }
}

fn invalid(detail: impl Into<String>) -> SpError {
    SpError::with_detail(ErrorCode::InvalidOutput, detail)
}

/// Comprueba que las salidas existen, no están vacías y cumplen lo esperado.
pub fn validate_output(paths: &[PathBuf], expect: Expect, pdf: &dyn PdfInspector) -> SpResult<()> {
    if paths.is_empty() {
        return Err(invalid("sin archivos de salida"));
    }
    if let Expect::Images(n) = expect
        && paths.len() != n
    {
        return Err(invalid(format!(
            "se esperaban {n} imágenes, hay {}",
            paths.len()
        )));
    }
    for p in paths {
        let len = std::fs::metadata(p)
            .map_err(|e| invalid(format!("{}: {e}", p.display())))?
            .len();
        if len == 0 {
            return Err(invalid(format!("{} está vacío", p.display())));
        }
        match expect {
            Expect::PdfPages(want) => {
                let got = pdf.page_count(p).map_err(|e| invalid(e.to_string()))?;
                if got == 0 || want.is_some_and(|w| w != got) {
                    return Err(invalid(format!("{got} páginas")));
                }
            }
            Expect::Ooxml => check_ooxml(p)?,
            Expect::Odf => check_odf(p)?,
            Expect::Images(_) | Expect::NonEmpty => {}
        }
    }
    Ok(())
}

fn check_ooxml(path: &Path) -> SpResult<()> {
    let file = File::open(path).map_err(|e| invalid(e.to_string()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| invalid(format!("no es ZIP: {e}")))?;
    zip.by_name("[Content_Types].xml")
        .map_err(|_| invalid("falta [Content_Types].xml"))?;
    Ok(())
}

fn check_odf(path: &Path) -> SpResult<()> {
    use std::io::Read;
    let file = File::open(path).map_err(|e| invalid(e.to_string()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| invalid(format!("no es ZIP: {e}")))?;
    let mut entry = zip
        .by_name("mimetype")
        .map_err(|_| invalid("falta mimetype"))?;
    let mut mime = String::new();
    entry
        .read_to_string(&mut mime)
        .map_err(|e| invalid(format!("mimetype ilegible: {e}")))?;
    if mime.trim().is_empty() {
        return Err(invalid("mimetype vacío"));
    }
    Ok(())
}
