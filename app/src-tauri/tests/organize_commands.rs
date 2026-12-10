//! Tarea `organize` en la app: validación de rutas y opciones, enrutado y una unión real con el
//! `qpdf.exe` del repositorio (se salta con `SKIP` si no está, salvo con `SP_REQUIRE_QPDF=1`).
#![allow(clippy::unwrap_used)]

use seraphin_pdf_app_lib::commands::{validate_spec, with_digital_sign, with_qpdf};
use seraphin_pdf_app_lib::organize::{MAX_INPUTS, OrganizeRunner, RoutingRunner, parse_options};
use serde_json::{Value, json};
use sp_convert::{Format, Registry};
use sp_core::{CancelToken, ErrorCode, JobCtx, JobRunner, JobSpec, OutputTarget, SpResult};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn spec(inputs: Vec<PathBuf>, options: Value) -> JobSpec {
    JobSpec {
        tool: "organize".into(),
        inputs,
        options,
        output: OutputTarget::NextToInput,
    }
}

fn code<T>(r: SpResult<T>) -> ErrorCode {
    r.err().expect("debía fallar").code
}

/// PDF mínimo válido de una página (con tabla de referencias exacta).
fn tiny_pdf(path: &Path) {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>".to_owned(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objs.len() + 1
    ));
    for o in offs {
        out.push_str(&format!("{o:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objs.len() + 1
    ));
    fs::write(path, out).unwrap();
}

#[test]
fn rejects_non_pdf_inputs_even_if_conversion_could_read_them() {
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("a.png");
    fs::write(&png, b"x").unwrap();
    // Aunque las capacidades de conversión incluyan PNG.
    let r = validate_spec(
        spec(vec![png], json!({"op": "merge"})),
        &[Format::Pdf, Format::Png],
    );
    assert_eq!(code(r), ErrorCode::Unsupported);
}

#[test]
fn rejects_unc_inputs_and_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    // La forma se rechaza antes de tocar disco o red: el mensaje es el de la comprobación de
    // ruta local, no el de una canonicalización fallida (`ruta: ...`).
    let unc = validate_spec(
        spec(
            vec![PathBuf::from(r"\\servidor\x\a.pdf")],
            json!({"op": "merge"}),
        ),
        &[],
    )
    .unwrap_err();
    assert_eq!(unc.code, ErrorCode::Unsupported);
    assert!(format!("{unc:?}").contains("disco local"), "{unc:?}");
    let mut s = spec(vec![pdf], json!({"op": "merge"}));
    s.output = OutputTarget::Folder(PathBuf::from(r"\\servidor\x"));
    let out = validate_spec(s, &[]).unwrap_err();
    assert_eq!(out.code, ErrorCode::Unsupported);
    assert!(format!("{out:?}").contains("disco local"), "{out:?}");
}

#[test]
fn accepts_pdf_even_without_conversion_sources() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let ok = validate_spec(spec(vec![pdf], json!({"op": "merge"})), &[]).unwrap();
    assert_eq!(ok.options["op"], "merge");
}

#[test]
fn unknown_op_and_bad_passwords_are_unsupported() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    for options in [
        json!({"op": "explotar"}),
        json!({}),
        Value::Null,
        json!({"op": "merge", "passwords": []}),
        json!({"op": "merge", "passwords": [null, "x"]}),
        json!({"op": "merge", "passwords": "x"}),
        json!({"op": "merge", "passwords": [3]}),
    ] {
        let r = validate_spec(spec(vec![pdf.clone()], options.clone()), &[]);
        assert_eq!(code(r), ErrorCode::Unsupported, "{options}");
    }
}

#[test]
fn too_many_inputs_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let many = vec![pdf; MAX_INPUTS + 1];
    let r = validate_spec(spec(many, json!({"op": "merge"})), &[]);
    assert_eq!(code(r), ErrorCode::TooLarge);
}

#[test]
fn parse_options_splits_passwords_and_never_echoes_them() {
    let (op, pw) = parse_options(
        &json!({"op": "extract", "pages": "1", "passwords": ["secreto", null, ""]}),
        3,
    )
    .unwrap();
    assert!(format!("{op:?}").contains("Extract"));
    assert_eq!(pw, vec![Some("secreto".to_owned()), None, None]);
    let err = parse_options(&json!({"op": "merge", "passwords": ["secreto"]}), 2).unwrap_err();
    assert!(!format!("{err:?}").contains("secreto"));
    // Fallos del propio serde (campo ajeno mal tipado) y contraseña que no es texto.
    for options in [
        json!({"op": "extract", "pages": 5, "passwords": ["secreto"]}),
        json!({"op": "extract", "pages": {"x": "secreto"}, "passwords": ["secreto"]}),
        json!({"op": "merge", "passwords": [{"p": "secreto"}]}),
        json!({"op": "merge", "passwords": {"a": "secreto"}}),
    ] {
        let err = parse_options(&options, 1).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported, "{options}");
        assert!(!format!("{err:?}").contains("secreto"), "{err:?}");
    }
}

#[test]
fn missing_qpdf_fails_the_job_with_engine_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let runner = OrganizeRunner::new(&dir.path().join("no-existe"));
    assert!(!runner.available());
    let ctx = JobCtx::for_test(CancelToken::new());
    let r = runner.run(&spec(vec![pdf], json!({"op": "merge"})), &ctx);
    assert_eq!(code(r), ErrorCode::EngineUnavailable);
}

struct Marker(&'static str);
impl JobRunner for Marker {
    fn run(&self, _: &JobSpec, _: &JobCtx) -> SpResult<sp_core::JobOutcome> {
        Err(sp_core::SpError::with_detail(
            ErrorCode::EngineFailed,
            self.0,
        ))
    }
}

#[test]
fn routing_picks_the_runner_by_tool() {
    let r = RoutingRunner::new(
        Arc::new(Marker("convert")),
        Arc::new(Marker("organize")),
        Arc::new(Marker("docops")),
    );
    let ctx = JobCtx::for_test(CancelToken::new());
    let mut s = spec(vec![], Value::Null);
    let detail = |s: &JobSpec| r.run(s, &ctx).unwrap_err().detail.unwrap();
    assert_eq!(detail(&s), "organize");
    s.tool = "convert".into();
    assert_eq!(detail(&s), "convert");
}

#[test]
fn merge_job_ends_with_one_output() {
    let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/qpdf/bin");
    if !vendor
        .join(format!("qpdf{}", std::env::consts::EXE_SUFFIX))
        .is_file()
    {
        assert!(
            std::env::var_os("SP_REQUIRE_QPDF").is_none_or(|v| v != "1"),
            "SP_REQUIRE_QPDF=1 y no hay vendor/qpdf/bin/qpdf.exe"
        );
        eprintln!("SKIP: sin vendor/qpdf (scripts/fetch-qpdf.ps1)");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a.pdf"), dir.path().join("b.pdf"));
    tiny_pdf(&a);
    tiny_pdf(&b);
    let s = validate_spec(
        spec(
            vec![a, b],
            json!({"op": "merge", "passwords": [null, null]}),
        ),
        &[],
    )
    .unwrap();
    let runner = RoutingRunner::new(
        Arc::new(Marker("convert")),
        Arc::new(OrganizeRunner::new(&vendor)),
        Arc::new(Marker("docops")),
    );
    let ctx = JobCtx::for_test(CancelToken::new());
    let out = runner.run(&s, &ctx).unwrap();
    assert_eq!(out.outputs.len(), 1);
    assert!(out.outputs[0].is_file());
    assert!(
        out.outputs[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("-unido")
    );
}

#[test]
fn capabilities_report_the_qpdf_engine() {
    let empty = Registry::new().capabilities();
    for (ready, availability) in [(true, "ready"), (false, "missing")] {
        let caps = with_qpdf(empty.clone(), ready);
        let qpdf = caps.engines.iter().find(|e| e.id == "qpdf").unwrap();
        assert_eq!(qpdf.availability, availability);
    }
}

#[test]
fn capabilities_report_digital_sign_only_where_it_works() {
    let caps = with_digital_sign(Registry::new().capabilities());
    let sign = caps.engines.iter().find(|e| e.id == "digital_sign");
    if cfg!(any(windows, target_os = "macos")) {
        assert_eq!(sign.unwrap().availability, "ready");
    } else {
        assert!(
            sign.is_none(),
            "fuera de Windows y macOS la firma no se anuncia"
        );
    }
}

#[test]
fn conversions_are_not_capped_by_the_organize_limit() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let mut s = spec(vec![pdf; MAX_INPUTS + 1], Value::Null);
    s.tool = "convert".into();
    let ok = validate_spec(s, &[Format::Pdf]).unwrap();
    assert_eq!(ok.inputs.len(), MAX_INPUTS + 1);
}

#[test]
fn a_bad_input_is_named_by_its_position_and_never_by_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let text = dir.path().join("secreto.txt");
    fs::write(&text, b"x").unwrap();
    let gone = dir.path().join("secreto.pdf");
    let user = |e: &sp_core::SpError| {
        assert!(e.user_detail, "{e:?}");
        let detail = e.detail.clone().unwrap();
        assert!(!detail.contains("secreto"), "{detail}");
        detail
    };

    let fail = |inputs: Vec<PathBuf>, options: Value| {
        validate_spec(spec(inputs, options), &[]).unwrap_err()
    };
    let merge = || json!({"op": "merge"});

    let e = fail(vec![pdf.clone(), pdf.clone(), gone.clone()], merge());
    assert_eq!(e.code, ErrorCode::Io);
    assert_eq!(user(&e), "No se encuentra el archivo 3 de la lista.");

    let e = fail(vec![pdf.clone(), text], merge());
    assert_eq!(e.code, ErrorCode::Unsupported);
    assert!(user(&e).contains("archivo 2 de la lista"), "{e:?}");

    // La interfaz no envía los archivos sin páginas: `positions` dice el lugar de cada uno.
    let e = fail(
        vec![pdf.clone(), gone.clone()],
        json!({"op": "merge", "positions": [2, 5]}),
    );
    assert_eq!(user(&e), "No se encuentra el archivo 5 de la lista.");
    for positions in [json!([1]), json!([0, 1]), json!("1"), json!([1, "x"])] {
        let e = fail(
            vec![pdf.clone(), pdf.clone()],
            json!({"op": "merge", "positions": positions}),
        );
        assert_eq!(e.code, ErrorCode::Unsupported, "{e:?}");
    }

    // Las demás herramientas, como antes.
    let mut s = spec(vec![gone], Value::Null);
    s.tool = "convert".into();
    let e = validate_spec(s, &[Format::Pdf]).unwrap_err();
    assert_eq!(e.code, ErrorCode::Unsupported);
    assert!(!e.user_detail);
}

#[test]
fn a_run_error_uses_the_list_position_sent_by_the_interface() {
    let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/qpdf/bin");
    if !vendor
        .join(format!("qpdf{}", std::env::consts::EXE_SUFFIX))
        .is_file()
    {
        assert!(
            std::env::var_os("SP_REQUIRE_QPDF").is_none_or(|v| v != "1"),
            "SP_REQUIRE_QPDF=1 y no hay vendor/qpdf/bin/qpdf.exe"
        );
        eprintln!("SKIP: sin vendor/qpdf (scripts/fetch-qpdf.ps1)");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a.pdf"), dir.path().join("b.pdf"));
    tiny_pdf(&a);
    fs::write(&b, b"%PDF-1.7 basura").unwrap();
    let s = validate_spec(
        spec(vec![a, b], json!({"op": "merge", "positions": [1, 3]})),
        &[],
    )
    .unwrap();
    let ctx = JobCtx::for_test(CancelToken::new());
    let e = OrganizeRunner::new(&vendor).run(&s, &ctx).unwrap_err();
    assert_eq!(e.code, ErrorCode::CorruptPdf);
    assert_eq!(e.detail.as_deref(), Some("Es el archivo 3 de la lista."));
}
