use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use pdfium_render::prelude::{
    PdfDocument, PdfSecurityHandlerRevision, Pdfium, PdfiumError, PdfiumInternalError,
};
use sp_core::{ErrorCode, SpError, SpResult};

/// Dueño del enlace a PDFium. Los documentos abiertos toman prestado de él.
pub struct PdfService {
    pub(crate) pdfium: Pdfium,
}

/// Documento abierto. Toma prestado de su [`PdfService`]; no es `Send`.
pub struct PdfDoc<'a> {
    pub(crate) doc: PdfDocument<'a>,
    /// Servicio que abrió el documento: hace falta para crear copias en memoria (p. ej.
    /// `render_background`, que nunca muta `doc`).
    pub(crate) service: &'a PdfService,
    /// Caché por página de los caminos rellenos con patrón ya confirmados (rutas de índices de
    /// objeto), para que `render_background` no repita los renders de `extract_page`.
    pub(crate) patterns: RefCell<HashMap<usize, Vec<Vec<usize>>>>,
}

impl PdfService {
    /// Carga `pdfium.dll` desde `pdfium_dir`.
    pub fn new(pdfium_dir: &Path) -> SpResult<Self> {
        let lib = Pdfium::pdfium_platform_library_name_at_path(pdfium_dir);
        // Comprobación previa: con un enlace ya inicializado, `Pdfium::default()` ignoraría la ruta.
        if !lib.is_file() {
            return Err(SpError::with_detail(
                ErrorCode::EngineUnavailable,
                format!("no existe {}", lib.display()),
            ));
        }
        let pdfium = match Pdfium::bind_to_library(&lib) {
            Ok(bindings) => Pdfium::new(bindings),
            // Ya hay un enlace en el proceso: se reutiliza (no vuelve a cargar la DLL).
            Err(PdfiumError::PdfiumLibraryBindingsAlreadyInitialized) => Pdfium::default(),
            Err(e) => {
                return Err(SpError::with_detail(
                    ErrorCode::EngineUnavailable,
                    format!("{}: {e:?}", lib.display()),
                ));
            }
        };
        Ok(Self { pdfium })
    }

    /// Abre un PDF. Contraseña ausente o incorrecta: `Password`; formato inválido: `CorruptPdf`.
    pub fn open(&self, path: &Path, password: Option<&str>) -> SpResult<PdfDoc<'_>> {
        let doc = self
            .pdfium
            .load_pdf_from_file(path, password)
            .map_err(map_open_error)?;
        Ok(PdfDoc {
            doc,
            service: self,
            patterns: RefCell::default(),
        })
    }
}

impl PdfDoc<'_> {
    pub fn page_count(&self) -> usize {
        usize::try_from(self.doc.pages().len()).unwrap_or(0)
    }

    /// `true` si el documento está cifrado, aunque se haya abierto sin contraseña (solo
    /// contraseña de propietario).
    #[must_use]
    pub fn is_encrypted(&self) -> bool {
        // Las revisiones que `pdfium-render` no conoce (AES-256) dan error: también están cifradas.
        !matches!(
            self.doc.permissions().security_handler_revision(),
            Ok(PdfSecurityHandlerRevision::Unprotected)
        )
    }

    /// Tamaño de la página en puntos (ancho, alto); `(0.0, 0.0)` si el índice no existe.
    pub fn page_size_pt(&self, index: usize) -> (f32, f32) {
        match self.page(index) {
            Ok(p) => (p.width().value, p.height().value),
            Err(_) => (0.0, 0.0),
        }
    }

    pub(crate) fn page(&self, index: usize) -> SpResult<pdfium_render::prelude::PdfPage<'_>> {
        let out_of_range = || SpError::with_detail(ErrorCode::Unsupported, "página fuera de rango");
        let idx = i32::try_from(index).map_err(|_| out_of_range())?;
        if index >= self.page_count() {
            return Err(out_of_range());
        }
        self.doc
            .pages()
            .get(idx)
            .map_err(|e| SpError::with_detail(ErrorCode::CorruptPdf, format!("{e:?}")))
    }
}

fn map_open_error(e: PdfiumError) -> SpError {
    match e {
        PdfiumError::IoError(io) => SpError::from(io),
        PdfiumError::PdfiumLibraryInternalError(inner) => match inner {
            PdfiumInternalError::PasswordError => SpError::new(ErrorCode::Password),
            PdfiumInternalError::FileError => SpError::with_detail(ErrorCode::Io, "FileError"),
            PdfiumInternalError::SecurityError => {
                SpError::with_detail(ErrorCode::Unsupported, "SecurityError")
            }
            other => SpError::with_detail(ErrorCode::CorruptPdf, format!("{other:?}")),
        },
        other => SpError::with_detail(ErrorCode::CorruptPdf, format!("{other:?}")),
    }
}

/// Servicio de pruebas apuntando a `vendor/pdfium/bin` del repositorio.
///
/// Requiere haber ejecutado `scripts/fetch-vendor.ps1`. Panica si falta la DLL.
#[cfg(any(test, feature = "test-util"))]
#[allow(clippy::expect_used)]
pub fn test_service() -> PdfService {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/pdfium/bin");
    PdfService::new(&dir)
        .expect("falta vendor/pdfium/bin/pdfium.dll: ejecuta scripts/fetch-vendor.ps1")
}

impl std::fmt::Debug for PdfService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfService").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for PdfDoc<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfDoc")
            .field("page_count", &self.page_count())
            .finish()
    }
}
