#![allow(clippy::unwrap_used)]

use seraphin_pdf_app_lib::commands::refresh_capabilities;
use sp_convert::{
    Availability, ConversionEngine, ConvertRequest, EngineId, Format, PdfInspector, Registry,
};
use sp_core::{JobCtx, SpResult};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// Motor cuya disponibilidad cambia en caliente (p. ej. se instala LibreOffice).
struct Flaky(Arc<AtomicBool>);

impl ConversionEngine for Flaky {
    fn id(&self) -> EngineId {
        EngineId::LibreOffice
    }
    fn supports(&self, from: Format, to: Format) -> bool {
        from == Format::Docx && to == Format::Pdf
    }
    fn probe(&self) -> Availability {
        if self.0.load(Ordering::SeqCst) {
            Availability::Ready
        } else {
            Availability::Missing("soffice".into())
        }
    }
    fn convert(&self, _: &ConvertRequest, _: &JobCtx) -> SpResult<Vec<PathBuf>> {
        Ok(vec![])
    }
}

#[allow(dead_code)]
struct NoPdf;
impl PdfInspector for NoPdf {
    fn page_count(&self, _: &std::path::Path) -> SpResult<usize> {
        Ok(1)
    }
}

#[test]
fn refresh_reprobes_engines_and_recomputes_sources() {
    let installed = Arc::new(AtomicBool::new(false));
    let mut reg = Registry::new();
    reg.register(Arc::new(Flaky(installed.clone())));
    let sources = RwLock::new(Vec::new());

    let before = reg.capabilities();
    assert!(!before.pairs[0].available);

    installed.store(true, Ordering::SeqCst);
    // Sin refresh, la caché sigue diciendo que falta.
    assert!(!reg.capabilities().pairs[0].available);
    let after = refresh_capabilities(&reg, &sources);
    assert!(after.pairs[0].available);
    assert_eq!(after.pairs[0].engine.as_deref(), Some("libre_office"));
    assert_eq!(*sources.read().unwrap(), vec![Format::Docx, Format::Zip]);
}
