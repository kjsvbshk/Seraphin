#![allow(clippy::unwrap_used)]

use sp_convert::{
    Availability, ConversionEngine, ConvertRequest, ConvertRunner, EngineId, Format, PdfInspector,
    Registry,
};
use sp_core::{
    CancelToken, ErrorCode, JobCtx, JobRunner, JobSpec, OutputTarget, SpError, SpResult,
    output_path,
};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

struct FakePdf;

impl PdfInspector for FakePdf {
    fn page_count(&self, _: &Path) -> SpResult<usize> {
        Ok(1)
    }
}

#[derive(Clone, Copy)]
enum Behavior {
    Fail,
    WriteOoxml,
    WriteOdf,
    WriteBytes,
    /// Escribe y, en la llamada número `n` (1-based), cancela la tarea.
    CancelOnCall(usize),
    /// Falla en la llamada número `n`; las demás escriben bytes.
    FailOnCall(usize),
}

struct Fake {
    id: EngineId,
    behavior: Behavior,
    calls: Arc<AtomicUsize>,
}

fn write_ooxml(path: &Path) {
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    z.start_file(
        "[Content_Types].xml",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    z.write_all(b"<x/>").unwrap();
    z.finish().unwrap();
}

fn write_odf(path: &Path) {
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    z.start_file("mimetype", zip::write::SimpleFileOptions::default())
        .unwrap();
    z.write_all(b"application/vnd.oasis.opendocument.text")
        .unwrap();
    z.finish().unwrap();
}

impl ConversionEngine for Fake {
    fn id(&self) -> EngineId {
        self.id
    }
    fn supports(&self, from: Format, to: Format) -> bool {
        from == Format::Pdf || (from == Format::Docx && to != Format::Zip)
    }
    fn probe(&self) -> Availability {
        Availability::Ready
    }
    fn convert(&self, req: &ConvertRequest, ctx: &JobCtx) -> SpResult<Vec<PathBuf>> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let out = output_path(&req.input, "-c", req.to.extension(), &req.output);
        match self.behavior {
            Behavior::Fail => return Err(SpError::new(ErrorCode::EngineFailed)),
            Behavior::FailOnCall(n) if n == call => {
                return Err(SpError::new(ErrorCode::EngineFailed));
            }
            Behavior::WriteOoxml => write_ooxml(&out),
            Behavior::WriteOdf => write_odf(&out),
            Behavior::WriteBytes | Behavior::FailOnCall(_) => fs::write(&out, b"datos").unwrap(),
            Behavior::CancelOnCall(n) => {
                fs::write(&out, b"datos").unwrap();
                if n == call {
                    ctx.cancel.cancel();
                }
            }
        }
        Ok(vec![out])
    }
}

fn runner(engines: &[(EngineId, Behavior)]) -> (ConvertRunner, Vec<Arc<AtomicUsize>>) {
    let mut r = Registry::new();
    let mut counters = Vec::new();
    for (id, behavior) in engines {
        let calls = Arc::new(AtomicUsize::new(0));
        counters.push(calls.clone());
        r.register(Arc::new(Fake {
            id: *id,
            behavior: *behavior,
            calls,
        }));
    }
    (ConvertRunner::new(Arc::new(r), Arc::new(FakePdf)), counters)
}

fn spec(inputs: Vec<PathBuf>, options: serde_json::Value) -> JobSpec {
    JobSpec {
        tool: "convert".into(),
        inputs,
        options,
        output: OutputTarget::NextToInput,
    }
}

fn ctx() -> JobCtx {
    JobCtx::for_test(CancelToken::new())
}

fn touch(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, b"x").unwrap();
    p
}

#[test]
fn failure_does_not_retry_other_engine_and_names_failing_engine() {
    let dir = tempfile::tempdir().unwrap();
    let input = touch(dir.path(), "a.docx");
    let (r, calls) = runner(&[
        (EngineId::MsOffice, Behavior::Fail),
        (EngineId::LibreOffice, Behavior::WriteOoxml),
    ]);
    let s = spec(vec![input], serde_json::json!({ "to": "pdf" }));
    let err = r.run(&s, &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::EngineFailed);
    assert_eq!(err.engine.as_deref(), Some("ms_office"));
    assert_eq!(calls[0].load(Ordering::SeqCst), 1);
    assert_eq!(
        calls[1].load(Ordering::SeqCst),
        0,
        "sin reintento automatico"
    );
}

#[test]
fn explicit_mode_uses_that_engine_only() {
    let dir = tempfile::tempdir().unwrap();
    let input = touch(dir.path(), "a.docx");
    let (r, calls) = runner(&[
        (EngineId::MsOffice, Behavior::WriteOoxml),
        (EngineId::LibreOffice, Behavior::Fail),
    ]);
    let opts = serde_json::json!({ "to": "pdf", "engine_mode": "libre_office" });
    let err = r.run(&spec(vec![input], opts), &ctx()).unwrap_err();
    assert_eq!(err.engine.as_deref(), Some("libre_office"));
    assert_eq!(calls[0].load(Ordering::SeqCst), 0);
}

#[test]
fn engine_mode_parsing() {
    let dir = tempfile::tempdir().unwrap();
    let input = touch(dir.path(), "a.docx");
    let (r, _) = runner(&[(EngineId::LibreOffice, Behavior::WriteBytes)]);
    let bad = serde_json::json!({ "to": "png", "engine_mode": "word" });
    let e = r.run(&spec(vec![input.clone()], bad), &ctx()).unwrap_err();
    assert_eq!(e.code, ErrorCode::Unsupported);
    for ok in [serde_json::json!(null), serde_json::json!("auto")] {
        let opts = serde_json::json!({ "to": "png", "engine_mode": ok });
        r.run(&spec(vec![input.clone()], opts), &ctx()).unwrap();
    }
}

#[test]
fn multiple_inputs_produce_outputs_for_each() {
    let dir = tempfile::tempdir().unwrap();
    let a = touch(dir.path(), "a.docx");
    let b = touch(dir.path(), "b.docx");
    let (r, _) = runner(&[(EngineId::LibreOffice, Behavior::WriteBytes)]);
    let s = spec(vec![a, b], serde_json::json!({ "to": "png" }));
    let out = r.run(&s, &ctx()).unwrap();
    assert_eq!(out.outputs.len(), 2);
    assert!(out.outputs.iter().all(|p| p.exists()));
}

#[test]
fn docx_target_is_validated_as_ooxml() {
    let dir = tempfile::tempdir().unwrap();
    let input = touch(dir.path(), "a.pdf");
    let opts = serde_json::json!({ "to": "docx" });

    let (good, _) = runner(&[(EngineId::Reflow, Behavior::WriteOoxml)]);
    let ok = good
        .run(&spec(vec![input.clone()], opts.clone()), &ctx())
        .unwrap();
    assert!(ok.outputs[0].exists());

    let (bad, _) = runner(&[(EngineId::Reflow, Behavior::WriteBytes)]);
    let err = bad.run(&spec(vec![input], opts), &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidOutput);
    assert_eq!(err.engine.as_deref(), Some("reflow"));
    let docx = fs::read_dir(dir.path())
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "docx")
        })
        .count();
    assert_eq!(
        docx, 1,
        "solo queda la salida valida de la primera ejecucion"
    );
}

#[test]
fn image_target_is_accepted_when_non_empty() {
    let dir = tempfile::tempdir().unwrap();
    let input = touch(dir.path(), "a.pdf");
    let (r, _) = runner(&[(EngineId::Image, Behavior::WriteBytes)]);
    let s = spec(vec![input], serde_json::json!({ "to": "jpeg" }));
    let out = r.run(&s, &ctx()).unwrap();
    assert!(out.outputs[0].extension().is_some_and(|e| e == "jpg"));
    assert_eq!(out.engine.as_deref(), Some("image"));
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn cancelling_midway_removes_outputs_already_produced_by_this_job() {
    let dir = tempfile::tempdir().unwrap();
    let inputs: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|n| touch(dir.path(), &format!("{n}.docx")))
        .collect();
    let (r, calls) = runner(&[(EngineId::LibreOffice, Behavior::CancelOnCall(2))]);
    let err = r
        .run(&spec(inputs, serde_json::json!({ "to": "png" })), &ctx())
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert_eq!(calls[0].load(Ordering::SeqCst), 2, "no llega a la tercera");
    assert_eq!(
        files_in(dir.path()),
        ["a.docx", "b.docx", "c.docx"],
        "sin resultados parciales"
    );
}

#[test]
fn failure_on_a_later_input_removes_earlier_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let inputs: Vec<_> = ["a", "b"]
        .iter()
        .map(|n| touch(dir.path(), &format!("{n}.docx")))
        .collect();
    let (r, _) = runner(&[(EngineId::LibreOffice, Behavior::FailOnCall(2))]);
    let err = r
        .run(&spec(inputs, serde_json::json!({ "to": "png" })), &ctx())
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::EngineFailed);
    assert_eq!(files_in(dir.path()), ["a.docx", "b.docx"]);
}

#[test]
fn cancel_arriving_on_the_last_input_still_discards_everything() {
    let dir = tempfile::tempdir().unwrap();
    let inputs: Vec<_> = ["a", "b"]
        .iter()
        .map(|n| touch(dir.path(), &format!("{n}.docx")))
        .collect();
    let (r, _) = runner(&[(EngineId::LibreOffice, Behavior::CancelOnCall(2))]);
    let err = r
        .run(&spec(inputs, serde_json::json!({ "to": "png" })), &ctx())
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert_eq!(files_in(dir.path()), ["a.docx", "b.docx"]);
}

#[test]
fn expired_deadline_stops_before_converting_and_reports_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let input = touch(dir.path(), "a.docx");
    let (r, calls) = runner(&[(EngineId::LibreOffice, Behavior::WriteBytes)]);
    let late = JobCtx::for_test_with_timeout(CancelToken::new(), std::time::Duration::ZERO);
    let err = r
        .run(
            &spec(vec![input], serde_json::json!({ "to": "png" })),
            &late,
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout);
    assert_eq!(calls[0].load(Ordering::SeqCst), 0);
}

#[test]
fn outcome_lists_every_engine_used_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let docx = touch(dir.path(), "a.docx");
    let pdf = touch(dir.path(), "b.pdf");
    // docx -> pdf: gana MsOffice (rango); pdf -> pdf: manda el orden de registro (LibreOffice).
    let (r, _) = runner(&[
        (EngineId::LibreOffice, Behavior::WriteBytes),
        (EngineId::MsOffice, Behavior::WriteBytes),
    ]);
    let out = r
        .run(
            &spec(vec![docx, pdf], serde_json::json!({ "to": "pdf" })),
            &ctx(),
        )
        .unwrap();
    assert_eq!(out.outputs.len(), 2);
    assert_eq!(out.engines, ["ms_office", "libre_office"]);
    assert_eq!(out.engine.as_deref(), Some("ms_office"));

    // Un solo motor para todo: aparece una vez.
    let (r, _) = runner(&[(EngineId::LibreOffice, Behavior::WriteBytes)]);
    let a = touch(dir.path(), "c.docx");
    let b = touch(dir.path(), "d.docx");
    let out = r
        .run(
            &spec(vec![a, b], serde_json::json!({ "to": "png" })),
            &ctx(),
        )
        .unwrap();
    assert_eq!(out.engines, ["libre_office"]);
}

struct EmptyOut;

impl ConversionEngine for EmptyOut {
    fn id(&self) -> EngineId {
        EngineId::Reflow
    }
    fn supports(&self, from: Format, _: Format) -> bool {
        from == Format::Pdf
    }
    fn probe(&self) -> Availability {
        Availability::Ready
    }
    fn convert(&self, req: &ConvertRequest, _: &JobCtx) -> SpResult<Vec<PathBuf>> {
        let out = output_path(&req.input, "-c", req.to.extension(), &req.output);
        fs::write(&out, b"").unwrap();
        Ok(vec![out])
    }
}

#[test]
fn text_and_odf_targets_get_a_real_expectation() {
    let dir = tempfile::tempdir().unwrap();
    let input = touch(dir.path(), "a.pdf");
    let to = |f: &str| serde_json::json!({ "to": f });

    // Texto: una salida vacía no se acepta.
    let mut reg = Registry::new();
    reg.register(Arc::new(EmptyOut));
    let empty = ConvertRunner::new(Arc::new(reg), Arc::new(FakePdf));
    let err = empty
        .run(&spec(vec![input.clone()], to("txt")), &ctx())
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidOutput);

    // Texto con contenido: bien.
    let (txt, _) = runner(&[(EngineId::Reflow, Behavior::WriteBytes)]);
    let ok = txt
        .run(&spec(vec![input.clone()], to("txt")), &ctx())
        .unwrap();
    assert!(ok.outputs[0].exists());

    // ODF: bytes sueltos no valen; un ZIP con `mimetype` sí.
    let (bad, _) = runner(&[(EngineId::Reflow, Behavior::WriteBytes)]);
    let err = bad
        .run(&spec(vec![input.clone()], to("odt")), &ctx())
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidOutput);
    let (good, _) = runner(&[(EngineId::Reflow, Behavior::WriteOdf)]);
    assert!(good.run(&spec(vec![input], to("odt")), &ctx()).is_ok());
}

/// Motor que convierte y además avisa (como Reflow con texto ilegible).
struct Noticing;

impl ConversionEngine for Noticing {
    fn id(&self) -> EngineId {
        EngineId::Reflow
    }
    fn supports(&self, from: Format, to: Format) -> bool {
        from == Format::Pdf && to == Format::Xlsx
    }
    fn probe(&self) -> Availability {
        Availability::Ready
    }
    fn convert(&self, req: &ConvertRequest, ctx: &JobCtx) -> SpResult<Vec<PathBuf>> {
        self.convert_with_notices(req, ctx).map(|(out, _)| out)
    }
    fn convert_with_notices(
        &self,
        req: &ConvertRequest,
        _ctx: &JobCtx,
    ) -> SpResult<(Vec<PathBuf>, Vec<String>)> {
        let out = output_path(&req.input, "-c", "xlsx", &req.output);
        write_ooxml(&out);
        Ok((vec![out], vec!["aviso del motor".into()]))
    }
}

#[test]
fn engine_notices_reach_the_job_outcome() {
    let dir = tempfile::tempdir().unwrap();
    let input = touch(dir.path(), "a.pdf");
    let mut reg = Registry::new();
    reg.register(Arc::new(Noticing));
    let r = ConvertRunner::new(Arc::new(reg), Arc::new(FakePdf));
    let out = r
        .run(
            &spec(vec![input], serde_json::json!({ "to": "xlsx" })),
            &ctx(),
        )
        .unwrap();
    assert_eq!(out.notices, vec!["aviso del motor".to_string()]);
}
