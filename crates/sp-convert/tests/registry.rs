#![allow(clippy::unwrap_used)]

use sp_convert::{
    Availability, ConversionEngine, ConvertRequest, EngineId, EngineMode, Format, Registry,
};
use sp_core::{ErrorCode, JobCtx, SpResult};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use strum::IntoEnumIterator;

struct Fake {
    id: EngineId,
    avail: Availability,
    probes: Arc<AtomicUsize>,
}

impl ConversionEngine for Fake {
    fn id(&self) -> EngineId {
        self.id
    }
    fn supports(&self, from: Format, to: Format) -> bool {
        from == Format::Docx && to == Format::Pdf
    }
    fn probe(&self) -> Availability {
        self.probes.fetch_add(1, Ordering::SeqCst);
        self.avail.clone()
    }
    fn convert(&self, _: &ConvertRequest, _: &JobCtx) -> SpResult<Vec<PathBuf>> {
        Ok(vec![])
    }
}

fn registry(ms: Availability, lo: Availability) -> (Registry, Arc<AtomicUsize>) {
    let probes = Arc::new(AtomicUsize::new(0));
    let mut r = Registry::new();
    // LibreOffice primero a propósito: la prioridad no depende del orden de registro.
    for (id, avail) in [(EngineId::LibreOffice, lo), (EngineId::MsOffice, ms)] {
        r.register(Arc::new(Fake {
            id,
            avail,
            probes: probes.clone(),
        }));
    }
    (r, probes)
}

#[test]
fn auto_prefers_ms_office_when_ready() {
    let (r, _) = registry(Availability::Ready, Availability::Ready);
    let e = r
        .select(Format::Docx, Format::Pdf, EngineMode::Auto)
        .unwrap();
    assert_eq!(e.id(), EngineId::MsOffice);
}

#[test]
fn auto_falls_to_libreoffice_when_ms_unlicensed() {
    let (r, _) = registry(Availability::Unlicensed, Availability::Ready);
    let e = r
        .select(Format::Docx, Format::Pdf, EngineMode::Auto)
        .unwrap();
    assert_eq!(e.id(), EngineId::LibreOffice);
}

#[test]
fn explicit_mode_never_switches_silently() {
    let (r, _) = registry(Availability::Unlicensed, Availability::Ready);
    let err = r
        .select(Format::Docx, Format::Pdf, EngineMode::MsOffice)
        .err()
        .unwrap();
    assert_eq!(err.code, ErrorCode::EngineUnavailable);
}

#[test]
fn nothing_ready_is_engine_unavailable() {
    let (r, _) = registry(
        Availability::Missing("x".into()),
        Availability::Failed("y".into()),
    );
    let err = r
        .select(Format::Docx, Format::Pdf, EngineMode::Auto)
        .err()
        .unwrap();
    assert_eq!(err.code, ErrorCode::EngineUnavailable);
}

#[test]
fn unsupported_pair_is_unsupported() {
    let (r, _) = registry(Availability::Ready, Availability::Ready);
    let err = r
        .select(Format::Png, Format::Docx, EngineMode::Auto)
        .err()
        .unwrap();
    assert_eq!(err.code, ErrorCode::Unsupported);
}

#[test]
fn fallback_skips_failed_engine() {
    let (r, _) = registry(Availability::Ready, Availability::Ready);
    let f = r
        .fallback(Format::Docx, Format::Pdf, EngineId::MsOffice)
        .unwrap();
    assert_eq!(f.id(), EngineId::LibreOffice);
    assert!(
        r.fallback(Format::Docx, Format::Pdf, EngineId::LibreOffice)
            .is_some_and(|e| e.id() == EngineId::MsOffice)
    );
    let (r, _) = registry(Availability::Unlicensed, Availability::Ready);
    assert!(
        r.fallback(Format::Docx, Format::Pdf, EngineId::LibreOffice)
            .is_none()
    );
}

#[test]
fn probe_is_cached_until_refresh() {
    let (r, probes) = registry(Availability::Ready, Availability::Ready);
    r.select(Format::Docx, Format::Pdf, EngineMode::Auto)
        .unwrap();
    r.select(Format::Docx, Format::Pdf, EngineMode::Auto)
        .unwrap();
    assert_eq!(
        probes.load(Ordering::SeqCst),
        1,
        "sondeo perezoso: solo el motor elegido"
    );
    r.refresh();
    assert_eq!(probes.load(Ordering::SeqCst), 3);
}

#[test]
fn engine_id_serializes_snake_case() {
    assert_eq!(
        serde_json::to_value(EngineId::LibreOffice).unwrap(),
        "libre_office"
    );
    assert_eq!(
        serde_json::to_value(EngineId::MsOffice).unwrap(),
        "ms_office"
    );
    assert_eq!(
        serde_json::from_value::<EngineMode>("ms_office".into()).unwrap(),
        EngineMode::MsOffice
    );
}

#[test]
fn source_formats_lists_formats_any_engine_can_read() {
    let (r, _) = registry(Availability::Ready, Availability::Ready);
    // ZIP → PDF lo resuelve el runner archivo a archivo, así que aparece con Docx → PDF.
    assert_eq!(r.source_formats(), vec![Format::Docx, Format::Zip]);
    assert!(Format::iter().any(|f| f == Format::Pdf));
    assert_eq!(Format::iter().count(), 28);
}

#[test]
fn capabilities_list_sources_targets_and_pair_availability() {
    let (r, _) = registry(Availability::Missing("Word".into()), Availability::Ready);
    let caps = r.capabilities();
    assert_eq!(caps.sources, vec![Format::Docx, Format::Zip]);
    assert_eq!(caps.targets, vec![Format::Pdf]);
    assert_eq!(caps.pairs.len(), 2);
    let pair = &caps.pairs[0];
    assert!(pair.available);
    assert_eq!(pair.engine.as_deref(), Some("libre_office"));
    assert!(pair.reason.is_none());

    // Con todos los motores caídos el par se informa como no disponible, con su motivo.
    let (r, _) = registry(
        Availability::Missing("Word".into()),
        Availability::Failed("no arranca".into()),
    );
    let caps = r.capabilities();
    let down = &caps.pairs[0];
    assert!(!down.available && down.engine.is_none());
    assert!(down.reason.as_deref().unwrap().contains("Word"));
    // Forma hacia el frontend.
    let json = serde_json::to_value(&caps).unwrap();
    assert_eq!(json["pairs"][0]["from"], "docx");
    assert_eq!(json["pairs"][0]["available"], false);
}
