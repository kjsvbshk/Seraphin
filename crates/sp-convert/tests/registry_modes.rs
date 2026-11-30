#![allow(clippy::unwrap_used)]

use sp_convert::{
    Availability, ConversionEngine, ConvertRequest, EngineId, EngineMode, Format, Registry,
};
use sp_core::{JobCtx, SpResult};
use std::path::PathBuf;
use std::sync::Arc;

struct Fake {
    id: EngineId,
    avail: Availability,
    pair: (Format, Format),
}

impl ConversionEngine for Fake {
    fn id(&self) -> EngineId {
        self.id
    }
    fn supports(&self, from: Format, to: Format) -> bool {
        (from, to) == self.pair
    }
    fn probe(&self) -> Availability {
        self.avail.clone()
    }
    fn convert(&self, _: &ConvertRequest, _: &JobCtx) -> SpResult<Vec<PathBuf>> {
        Ok(vec![])
    }
}

fn fake(id: EngineId, avail: Availability, pair: (Format, Format)) -> Arc<Fake> {
    Arc::new(Fake { id, avail, pair })
}

#[test]
fn explicit_mode_ignored_when_that_engine_does_not_handle_pair() {
    let mut r = Registry::new();
    r.register(fake(
        EngineId::MsOffice,
        Availability::Ready,
        (Format::Docx, Format::Pdf),
    ));
    r.register(fake(
        EngineId::Image,
        Availability::Ready,
        (Format::Pdf, Format::Png),
    ));
    let e = r
        .select(Format::Pdf, Format::Png, EngineMode::MsOffice)
        .unwrap();
    assert_eq!(e.id(), EngineId::Image);
}

#[test]
fn unavailable_error_carries_reason() {
    let mut r = Registry::new();
    r.register(fake(
        EngineId::MsOffice,
        Availability::Unlicensed,
        (Format::Docx, Format::Pdf),
    ));
    r.register(fake(
        EngineId::LibreOffice,
        Availability::Missing("soffice".into()),
        (Format::Docx, Format::Pdf),
    ));
    let err = r
        .select(Format::Docx, Format::Pdf, EngineMode::Auto)
        .err()
        .unwrap();
    let d = err.detail.unwrap();
    assert!(d.contains("sin licencia") && d.contains("soffice"), "{d}");
}

#[test]
fn as_str_matches_serde_for_all_engines() {
    for id in [
        EngineId::LibreOffice,
        EngineId::MsOffice,
        EngineId::Reflow,
        EngineId::Image,
        EngineId::WebView,
    ] {
        assert_eq!(serde_json::to_value(id).unwrap(), id.as_str());
    }
}

#[test]
fn format_serde_aliases() {
    for (s, f) in [
        ("jpeg", Format::Jpg),
        ("jfif", Format::Jpg),
        ("tif", Format::Tiff),
        ("htm", Format::Html),
        ("pdf", Format::Pdf),
    ] {
        assert_eq!(serde_json::from_value::<Format>(s.into()).unwrap(), f);
    }
}

#[test]
fn auto_pdf_to_docx_prefers_reflow_then_word() {
    let pair = (Format::Pdf, Format::Docx);
    // Word registrado antes: aun así gana el motor propio si está listo.
    let mut r = Registry::new();
    r.register(fake(EngineId::MsOffice, Availability::Ready, pair));
    r.register(fake(EngineId::LibreOffice, Availability::Ready, pair));
    r.register(fake(EngineId::Reflow, Availability::Ready, pair));
    let e = r.select(pair.0, pair.1, EngineMode::Auto).unwrap();
    assert_eq!(e.id(), EngineId::Reflow);

    // Sin Reflow listo, Word va antes que cualquier otro registrado antes que él.
    let mut r = Registry::new();
    r.register(fake(EngineId::LibreOffice, Availability::Ready, pair));
    r.register(fake(
        EngineId::Reflow,
        Availability::Missing("x".into()),
        pair,
    ));
    r.register(fake(EngineId::MsOffice, Availability::Ready, pair));
    let e = r.select(pair.0, pair.1, EngineMode::Auto).unwrap();
    assert_eq!(e.id(), EngineId::MsOffice);
}
