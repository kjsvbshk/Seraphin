//! Tarea `docops` en la app: validación de entradas y opciones antes de encolar, enrutado, y que
//! ninguna contraseña salga en errores ni en `Debug`.
#![allow(clippy::unwrap_used)]

use seraphin_pdf_app_lib::commands::validate_spec;
use seraphin_pdf_app_lib::docops::{DocopsRunner, QueryTokens};
use seraphin_pdf_app_lib::organize::{OrganizeRunner, RoutingRunner};
use serde_json::{Value, json};
use sp_core::{
    CancelToken, ErrorCode, JobCtx, JobRunner, JobSpec, OutputTarget, SpError, SpResult,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn spec(inputs: Vec<PathBuf>, options: Value) -> JobSpec {
    JobSpec {
        tool: "docops".into(),
        inputs,
        options,
        output: OutputTarget::NextToInput,
    }
}

fn code<T>(r: SpResult<T>) -> ErrorCode {
    r.err().expect("debía fallar").code
}

fn tiny_pdf(path: &Path) {
    pdf_with_pages(path, 1);
}

/// Un PDF de `pages` páginas en blanco.
fn pdf_with_pages(path: &Path, pages: usize) {
    let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", i + 3)).collect();
    let mut objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {pages} >>",
            kids.join(" ")
        ),
    ];
    for _ in 0..pages {
        objs.push("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>".to_owned());
    }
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

fn text_mark() -> Value {
    json!({"op": "watermark", "content": {"kind": "text", "text": "BORRADOR", "size_pt": 48.0, "ink": "gray"},
           "layout": "center", "angle": 45, "opacity": 40})
}

fn image_mark() -> Value {
    json!({"op": "watermark", "content": {"kind": "image", "width_percent": 50},
           "layout": "center", "angle": 0, "opacity": 40})
}

fn assert_clean(err: &SpError, secret: &str) {
    assert!(!format!("{err:?}").contains(secret), "{err:?}");
    assert!(!format!("{err}").contains(secret), "{err}");
}

struct Marker(&'static str);
impl JobRunner for Marker {
    fn run(&self, _: &JobSpec, _: &JobCtx) -> SpResult<sp_core::JobOutcome> {
        Err(SpError::with_detail(ErrorCode::EngineFailed, self.0))
    }
}

fn router() -> RoutingRunner {
    RoutingRunner::new(
        Arc::new(Marker("convert")),
        Arc::new(Marker("organize")),
        Arc::new(Marker("docops")),
    )
}

#[test]
fn routes_docops() {
    let ctx = JobCtx::for_test(CancelToken::new());
    let detail = |s: &JobSpec| router().run(s, &ctx).unwrap_err().detail.unwrap();
    assert_eq!(detail(&spec(vec![], Value::Null)), "docops");
}

#[test]
fn convert_and_organize_still_route() {
    let ctx = JobCtx::for_test(CancelToken::new());
    let mut s = spec(vec![], Value::Null);
    s.tool = "convert".into();
    assert_eq!(
        router().run(&s, &ctx).unwrap_err().detail.unwrap(),
        "convert"
    );
    s.tool = "organize".into();
    assert_eq!(
        router().run(&s, &ctx).unwrap_err().detail.unwrap(),
        "organize"
    );
}

#[test]
fn accepts_every_operation_with_its_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let png = dir.path().join("m.png");
    fs::write(&png, b"x").unwrap();
    let jpeg = dir.path().join("m.JPEG");
    fs::write(&jpeg, b"x").unwrap();
    for options in [
        json!({"op": "protect", "new_password": "clave"}),
        json!({"op": "unlock", "password": "clave"}),
        json!({"op": "flatten"}),
        json!({"op": "page_numbers", "position": "bottom_center", "margin": "small", "format": "number"}),
        text_mark(),
        json!({"op": "compress", "level": "strong", "engine_mode": "auto", "inputs": ["x"]}),
        json!({"op": "crop", "area": {"x": 1, "y": 2, "w": 30, "h": 40}, "reference": 1}),
        json!({"op": "crop", "area": {"x": 1, "y": 2, "w": 30, "h": 40}, "pages": "1-2"}),
        json!({"op": "redact", "areas": [{"page": 1, "at": {"x": 1, "y": 2, "w": 30, "h": 40}}]}),
        json!({"op": "redact", "keep_text": true, "areas": [{"page": 1, "at": {"x": 1, "y": 2, "w": 30, "h": 40}}]}),
        json!({"op": "fill_form", "values": {"nombre": ["Ana"]}, "flatten": true}),
        json!({"op": "annotate", "add": [{"page": 1, "mark": {"type": "note", "at": [1, 2], "text": "a", "color": "#ffd400"}}]}),
        json!({"op": "annotate", "remove": [{"page": 1, "index": 0, "key": "0123"}]}),
        json!({"op": "pdf_a"}),
    ] {
        let ok = validate_spec(spec(vec![pdf.clone()], options.clone()), &[]);
        assert!(ok.is_ok(), "{options}: {ok:?}");
    }
    for image in [png, jpeg] {
        let ok = validate_spec(spec(vec![pdf.clone(), image], image_mark()), &[]).unwrap();
        assert_eq!(ok.inputs.len(), 2);
    }
}

#[test]
fn rejects_wrong_input_count() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let png = dir.path().join("m.png");
    fs::write(&png, b"x").unwrap();
    // Sin entradas, dos para una operación que usa una, una para marca de imagen y dos para marca de texto.
    for (inputs, options) in [
        (vec![], json!({"op": "flatten"})),
        (vec![pdf.clone(), pdf.clone()], json!({"op": "flatten"})),
        (vec![pdf.clone(), png.clone()], json!({"op": "pdf_a"})),
        (vec![pdf.clone(), png.clone()], json!({"op": "unlock"})),
        (
            vec![pdf.clone(), png.clone()],
            json!({"op": "crop", "area": {"x": 1, "y": 2, "w": 30, "h": 40}}),
        ),
        (vec![pdf.clone()], image_mark()),
        (vec![pdf.clone(), png.clone()], text_mark()),
        (vec![pdf.clone(), png.clone(), png.clone()], image_mark()),
    ] {
        let r = validate_spec(spec(inputs, options.clone()), &[]);
        assert_eq!(code(r), ErrorCode::Unsupported, "{options}");
    }
}

fn edit_op(op: &str) -> Value {
    json!({"op": op, "items": [{"page": 1, "element":
        {"type": "image", "at": {"x": 10, "y": 10, "w": 50, "h": 20}, "source": 0}}]})
}

#[test]
fn edit_and_sign_accept_the_pdf_and_its_images() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let png = dir.path().join("m.png");
    fs::write(&png, b"x").unwrap();
    let jpeg = dir.path().join("n.jpg");
    fs::write(&jpeg, b"x").unwrap();
    for op in ["edit", "sign"] {
        for images in [0, 1, 2, 50] {
            let mut inputs = vec![pdf.clone()];
            inputs.extend((0..images).map(|i| {
                if i % 2 == 0 {
                    png.clone()
                } else {
                    jpeg.clone()
                }
            }));
            let ok = validate_spec(spec(inputs, edit_op(op)), &[]).unwrap();
            assert_eq!(ok.inputs.len(), images + 1, "{op}");
        }
        // Más de 50 imágenes, o ninguna entrada.
        let mut inputs = vec![pdf.clone()];
        inputs.extend(std::iter::repeat_n(png.clone(), 51));
        assert_eq!(
            code(validate_spec(spec(inputs, edit_op(op)), &[])),
            ErrorCode::Unsupported
        );
        assert_eq!(
            code(validate_spec(spec(vec![], edit_op(op)), &[])),
            ErrorCode::Unsupported
        );
        // Todas las imágenes se validan, no solo la primera.
        for bad in ["m.gif", "m.pdf", "m"] {
            let other = dir.path().join(bad);
            fs::write(&other, b"x").unwrap();
            let inputs = vec![pdf.clone(), png.clone(), other];
            assert_eq!(
                code(validate_spec(spec(inputs, edit_op(op)), &[])),
                ErrorCode::Unsupported,
                "{bad}"
            );
        }
        let unc = PathBuf::from(r"\\servidor\x\m.png");
        let inputs = vec![pdf.clone(), png.clone(), unc];
        let e = validate_spec(spec(inputs, edit_op(op)), &[]).unwrap_err();
        assert!(format!("{e:?}").contains("disco local"), "{e:?}");
        assert_clean(&e, "servidor");
        let inputs = vec![pdf.clone(), png.clone(), dir.path().join("secreto.png")];
        let e = validate_spec(spec(inputs, edit_op(op)), &[]).unwrap_err();
        assert_eq!(e.code, ErrorCode::Io);
        assert!(format!("{e:?}").contains("la imagen 2"), "{e:?}");
        assert_clean(&e, "secreto");
    }
}

#[test]
fn edit_text_and_apply_redactions_take_only_the_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let edit = json!({"page": 1, "at": {"x": 10, "y": 10, "w": 200, "h": 30},
        "text": "nuevo", "glyphs": 5, "size": 12, "color": "#000000",
        "family": "serif", "bold": true, "align": "center", "justify": false,
        "line_height": 14.4, "baseline": 9.6});
    for op in [
        json!({"op": "edit_text", "edits": [edit.clone()]}),
        json!({"op": "apply_redactions", "areas": [], "keep_text": true}),
        json!({"op": "compose", "steps": [
            {"op": "edit_text", "edits": [edit.clone()]},
            {"op": "apply_redactions", "areas": [{"page": 1, "at": {"x": 1, "y": 1, "w": 5, "h": 5}}], "keep_text": true}
        ]}),
    ] {
        let ok = validate_spec(spec(vec![pdf.clone()], op.clone()), &[]).unwrap();
        assert_eq!(ok.inputs.len(), 1);
        // Ninguna lleva imágenes sueltas.
        if op["op"] != "compose" {
            assert_eq!(
                code(validate_spec(spec(vec![pdf.clone(), pdf.clone()], op), &[])),
                ErrorCode::Unsupported
            );
        }
    }
    // Un párrafo sin caja no llega a la cola.
    let bad = json!({"op": "edit_text", "edits": [{"page": 1, "text": "x"}]});
    assert_eq!(
        code(validate_spec(spec(vec![pdf], bad), &[])),
        ErrorCode::Unsupported
    );
}

#[test]
fn compose_takes_the_pdf_and_the_images_of_its_steps() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let png = dir.path().join("m.png");
    fs::write(&png, b"x").unwrap();
    let compose = || {
        json!({"op": "compose",
        "pages": [{"source": 1, "page": 1}, {"blank": [595.0, 842.0]}],
        "steps": [
            {"op": "edit", "images": [0], "items": [{"page": 1, "element":
                {"type": "image", "at": {"x": 10, "y": 10, "w": 50, "h": 20}, "source": 0}}]},
            {"op": "page_numbers", "position": "bottom_center", "margin": "medium", "format": "of_total"},
        ]})
    };
    for images in [0, 1, 50] {
        let mut inputs = vec![pdf.clone()];
        inputs.extend(std::iter::repeat_n(png.clone(), images));
        let ok = validate_spec(spec(inputs, compose()), &[]).unwrap();
        assert_eq!(ok.inputs.len(), images + 1);
    }
    let mut inputs = vec![pdf.clone()];
    inputs.extend(std::iter::repeat_n(png.clone(), 51));
    assert_eq!(
        code(validate_spec(spec(inputs, compose()), &[])),
        ErrorCode::Unsupported
    );
    // Las imágenes se validan como las de editar.
    let other = dir.path().join("m.gif");
    fs::write(&other, b"x").unwrap();
    assert_eq!(
        code(validate_spec(
            spec(vec![pdf.clone(), other], compose()),
            &[]
        )),
        ErrorCode::Unsupported
    );
    // Un paso que no existe no llega a la cola.
    let bad = json!({"op": "compose", "steps": [{"op": "no_existe"}]});
    assert_eq!(
        code(validate_spec(spec(vec![pdf], bad), &[])),
        ErrorCode::Unsupported
    );
}

#[test]
fn a_signature_that_is_gone_says_to_make_it_again() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let gone = dir.path().join("sp-docops-sig-1-2-0").join("firma.png");
    let e = validate_spec(spec(vec![pdf, gone], edit_op("sign")), &[]).unwrap_err();
    assert_eq!(e.code, ErrorCode::Io);
    assert!(e.user_detail);
    assert!(
        e.detail
            .as_deref()
            .is_some_and(|d| d.contains("vuelve a crearla")),
        "{e:?}"
    );
}

#[test]
fn reading_another_pdf_cancels_the_queries_of_the_previous_one() {
    let tokens = QueryTokens::default();
    let first = tokens.for_document(Path::new("C:/a.pdf"));
    let again = tokens.for_document(Path::new("C:/a.pdf"));
    assert!(!first.is_cancelled() && !again.is_cancelled());
    let other = tokens.for_document(Path::new("C:/b.pdf"));
    assert!(first.is_cancelled() && again.is_cancelled());
    assert!(!other.is_cancelled());
    // Volver al primero no resucita lo cancelado: empieza de nuevo.
    let back = tokens.for_document(Path::new("C:/a.pdf"));
    assert!(other.is_cancelled() && !back.is_cancelled());
}

#[test]
fn rejects_non_pdf_document() {
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("m.png");
    fs::write(&png, b"x").unwrap();
    let r = validate_spec(spec(vec![png], json!({"op": "flatten"})), &[]);
    assert_eq!(code(r), ErrorCode::Unsupported);
}

#[test]
fn rejects_non_image_watermark() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    for name in ["m.gif", "m.bmp", "m.webp", "m.pdf", "m.txt", "m"] {
        let other = dir.path().join(name);
        fs::write(&other, b"x").unwrap();
        let r = validate_spec(spec(vec![pdf.clone(), other], image_mark()), &[]);
        assert_eq!(code(r), ErrorCode::Unsupported, "{name}");
    }
    // Una imagen que no existe: se dice sin nombrar la ruta.
    let gone = dir.path().join("secreto.png");
    let e = validate_spec(spec(vec![pdf, gone], image_mark()), &[]).unwrap_err();
    assert_eq!(e.code, ErrorCode::Io);
    assert!(e.user_detail);
    assert_clean(&e, "secreto");
}

#[test]
fn rejects_network_path() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let unc_pdf = PathBuf::from(r"\\servidor\x\a.pdf");
    let e = validate_spec(spec(vec![unc_pdf], json!({"op": "flatten"})), &[]).unwrap_err();
    assert_eq!(e.code, ErrorCode::Unsupported);
    assert!(format!("{e:?}").contains("disco local"), "{e:?}");
    let unc_img = PathBuf::from(r"\\servidor\x\m.png");
    let e = validate_spec(spec(vec![pdf.clone(), unc_img], image_mark()), &[]).unwrap_err();
    assert_eq!(e.code, ErrorCode::Unsupported);
    assert!(format!("{e:?}").contains("disco local"), "{e:?}");
    assert_clean(&e, "servidor");
    let mut s = spec(vec![pdf], json!({"op": "flatten"}));
    s.output = OutputTarget::Folder(PathBuf::from(r"\\servidor\x"));
    assert_eq!(code(validate_spec(s, &[])), ErrorCode::Unsupported);
}

#[test]
fn bad_op_rejected_before_enqueue() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    for options in [
        json!({"op": "explotar"}),
        json!({}),
        Value::Null,
        json!("flatten"),
        json!({"op": "protect"}),
        json!({"op": "compress", "level": "extremo"}),
        json!({"op": "unlock", "password": 7}),
        json!({"op": "unlock", "password": ["x"]}),
        json!({"op": "page_numbers", "position": "arriba"}),
    ] {
        let r = validate_spec(spec(vec![pdf.clone()], options.clone()), &[]);
        assert_eq!(code(r), ErrorCode::Unsupported, "{options}");
    }
}

#[test]
fn wrong_typed_passwords_are_never_echoed() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    for options in [
        json!({"op": "protect", "new_password": 98765432}),
        json!({"op": "protect", "new_password": {"x": "secreto98765432"}}),
        json!({"op": "protect", "new_password": ["secreto98765432"]}),
        json!({"op": "unlock", "password": {"x": "secreto98765432"}}),
        json!({"op": "flatten", "password": ["secreto98765432"]}),
        json!({"op": "compress", "level": "secreto98765432", "password": "secreto98765432"}),
        json!({"op": "secreto98765432", "password": "secreto98765432"}),
    ] {
        let e = validate_spec(spec(vec![pdf.clone()], options.clone()), &[]).unwrap_err();
        assert_eq!(e.code, ErrorCode::Unsupported, "{options}");
        assert_clean(&e, "secreto98765432");
        assert_clean(&e, "98765432");
    }
}

#[test]
fn job_spec_debug_hides_passwords() {
    let s = spec(
        vec![],
        json!({"op": "protect", "new_password": "secreto98765432", "password": "otra98765432", "passwords": ["tercera98765432"]}),
    );
    let text = format!("{s:?}");
    for secret in ["secreto98765432", "otra98765432", "tercera98765432"] {
        assert!(!text.contains(secret), "{text}");
    }
    assert!(text.contains("protect"), "{text}");
}

#[test]
fn missing_qpdf_engine_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let runner = DocopsRunner::new(
        &dir.path().join("no-existe"),
        Arc::new(sp_pdf::test_service()),
    );
    assert!(!runner.available());
    let ctx = JobCtx::for_test(CancelToken::new());
    let r = runner.run(&spec(vec![pdf], json!({"op": "flatten"})), &ctx);
    assert_eq!(code(r), ErrorCode::EngineUnavailable);
}

#[test]
fn protect_job_ends_with_one_output_and_errors_hide_the_password() {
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
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let runner = RoutingRunner::new(
        Arc::new(Marker("convert")),
        Arc::new(OrganizeRunner::new(&vendor)),
        Arc::new(DocopsRunner::new(&vendor, Arc::new(sp_pdf::test_service()))),
    );
    let ctx = JobCtx::for_test(CancelToken::new());
    let s = validate_spec(
        spec(
            vec![pdf.clone()],
            json!({"op": "protect", "new_password": "clave-buena"}),
        ),
        &[],
    )
    .unwrap();
    let out = runner.run(&s, &ctx).unwrap();
    assert_eq!(out.outputs.len(), 1);
    assert!(out.outputs[0].is_file());
    assert!(
        out.outputs[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("-protegido")
    );
    // Una contraseña que qpdf no admitiría falla sin repetirla.
    let s = validate_spec(
        spec(
            vec![pdf],
            json!({"op": "protect", "new_password": "secreto\u{1a}98765432"}),
        ),
        &[],
    )
    .unwrap();
    let e = runner.run(&s, &ctx).unwrap_err();
    assert_clean(&e, "secreto");
}

#[test]
fn form_values_are_never_echoed_nor_shown() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    for options in [
        json!({"op": "fill_form", "values": {"nombre": "secreto98765432"}}),
        json!({"op": "fill_form", "values": {"nombre": [98765432]}}),
        json!({"op": "fill_form", "values": "secreto98765432"}),
    ] {
        let e = validate_spec(spec(vec![pdf.clone()], options.clone()), &[]).unwrap_err();
        assert_clean(&e, "secreto98765432");
        assert_clean(&e, "98765432");
    }
    let s = spec(
        vec![pdf],
        json!({"op": "fill_form", "values": {"nombre": ["secreto98765432"]}}),
    );
    assert!(!format!("{s:?}").contains("secreto98765432"), "{s:?}");
}

#[test]
fn annotation_text_is_never_echoed_nor_shown() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let e = validate_spec(
        spec(
            vec![pdf.clone()],
            json!({"op": "annotate", "add": [{"page": 1, "mark": {"type": "note", "at": [1, 2], "text": 98765432}}]}),
        ),
        &[],
    )
    .unwrap_err();
    assert_clean(&e, "98765432");
    let s = spec(
        vec![pdf],
        json!({"op": "annotate", "add": [{"page": 1, "mark": {"type": "note", "at": [1, 2], "text": "secreto98765432", "color": "#000000"}}]}),
    );
    assert!(!format!("{s:?}").contains("secreto98765432"), "{s:?}");
}

#[test]
fn listing_annotations_and_text_validates_the_path_without_echoing_it() {
    let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/qpdf/bin");
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("privado98765432.txt");
    fs::write(&text, b"x").unwrap();
    let runner = DocopsRunner::new(&vendor, Arc::new(sp_pdf::test_service()));
    for path in [
        text,
        dir.path().join("privado98765432.pdf"),
        PathBuf::from(r"\\servidor\x\privado98765432.pdf"),
        PathBuf::from("privado98765432.pdf"),
    ] {
        for e in [
            runner
                .annotations(&path, Some("clave98765432"))
                .unwrap_err(),
            runner
                .text_lines(&path, Some("clave98765432"), 1)
                .unwrap_err(),
        ] {
            assert!(
                matches!(e.code, ErrorCode::Unsupported | ErrorCode::Io),
                "{e:?}"
            );
            assert_clean(&e, "98765432");
        }
    }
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
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    assert!(runner.annotations(&pdf, None).unwrap().is_empty());
    assert!(runner.text_lines(&pdf, None, 1).is_ok());
    assert_eq!(
        runner.text_lines(&pdf, None, 99).unwrap_err().code,
        ErrorCode::Unsupported
    );
    // Lo que se guarda de un documento deja de valer en cuanto el archivo cambia.
    assert_eq!(
        runner.text_lines(&pdf, None, 2).unwrap_err().code,
        ErrorCode::Unsupported
    );
    pdf_with_pages(&pdf, 2);
    assert!(runner.text_lines(&pdf, None, 2).is_ok());
}

#[test]
fn listing_fields_validates_the_path_without_echoing_it() {
    let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/qpdf/bin");
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("privado98765432.txt");
    fs::write(&text, b"x").unwrap();
    let runner = DocopsRunner::new(&vendor, Arc::new(sp_pdf::test_service()));
    for path in [
        text,
        dir.path().join("privado98765432.pdf"),
        PathBuf::from(r"\\servidor\x\privado98765432.pdf"),
        PathBuf::from("privado98765432.pdf"),
    ] {
        let e = runner
            .form_fields(&path, Some("clave98765432"))
            .unwrap_err();
        assert!(
            matches!(e.code, ErrorCode::Unsupported | ErrorCode::Io),
            "{e:?}"
        );
        assert_clean(&e, "98765432");
    }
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
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    assert!(runner.form_fields(&pdf, None).unwrap().is_empty());
}

// --- Firma digital -------------------------------------------------------------------------

const PFX_PASSWORD: &str = "Seraphin-prueba-1";

fn pfx_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/sign/rsa2048.pfx")
}

fn digital_sign(image: bool) -> Value {
    let element = if image {
        json!({"type": "image", "at": {"x": 20, "y": 20, "w": 120, "h": 40}, "source": 0})
    } else {
        json!({"type": "rect", "at": {"x": 20, "y": 20, "w": 120, "h": 40}, "stroke": "#722f38", "fill": null, "width": 1})
    };
    json!({"op": "digital_sign", "field": {"page": 1, "element": element},
           "reason": "Conforme", "location": "Lima", "pfx_password": PFX_PASSWORD})
}

#[test]
fn digital_sign_takes_the_pdf_the_certificate_and_maybe_its_image() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let pfx = dir.path().join("c.pfx");
    fs::write(&pfx, b"x").unwrap();
    let p12 = dir.path().join("c.P12");
    fs::write(&p12, b"x").unwrap();
    let png = dir.path().join("m.png");
    fs::write(&png, b"x").unwrap();
    let invisible = json!({"op": "digital_sign", "pfx_password": PFX_PASSWORD});
    for (inputs, options) in [
        (vec![pdf.clone(), pfx.clone()], invisible.clone()),
        (vec![pdf.clone(), p12.clone()], invisible.clone()),
        (
            vec![pdf.clone(), pfx.clone()],
            json!({"op": "digital_sign"}),
        ),
        (vec![pdf.clone(), pfx.clone()], digital_sign(false)),
        (
            vec![pdf.clone(), pfx.clone(), png.clone()],
            digital_sign(true),
        ),
    ] {
        let ok = validate_spec(spec(inputs.clone(), options.clone()), &[]);
        assert_eq!(
            ok.map(|s| s.inputs.len()).ok(),
            Some(inputs.len()),
            "{options}"
        );
    }
    // Sin certificado, el certificado en el sitio del PDF, imagen sobrante o que falta.
    for (inputs, options) in [
        (vec![pdf.clone()], invisible.clone()),
        (vec![pfx.clone(), pdf.clone()], invisible.clone()),
        (
            vec![pdf.clone(), pfx.clone(), png.clone()],
            invisible.clone(),
        ),
        (
            vec![pdf.clone(), pfx.clone(), png.clone()],
            digital_sign(false),
        ),
        (vec![pdf.clone(), pfx.clone()], digital_sign(true)),
        (vec![pdf.clone(), png.clone()], invisible.clone()),
        (vec![pdf.clone(), pdf.clone()], invisible.clone()),
    ] {
        let r = validate_spec(spec(inputs, options.clone()), &[]);
        assert_eq!(code(r), ErrorCode::Unsupported, "{options}");
    }
    // El certificado se valida como cualquier entrada, sin decir su ruta.
    // Una ruta de red (`\\servidor\…`) y una relativa a la raíz de la unidad (`\servidor\…`).
    for remote in [r"\\servidor\x\c.pfx", r"\servidor\x\c.pfx"] {
        let e = validate_spec(
            spec(vec![pdf.clone(), PathBuf::from(remote)], invisible.clone()),
            &[],
        )
        .unwrap_err();
        assert!(format!("{e:?}").contains("disco local"), "{remote}: {e:?}");
        assert_clean(&e, "servidor");
    }
    let gone = dir.path().join("secreto.pfx");
    let e = validate_spec(spec(vec![pdf.clone(), gone], invisible.clone()), &[]).unwrap_err();
    assert_eq!(e.code, ErrorCode::Io);
    assert!(format!("{e:?}").contains("el certificado"), "{e:?}");
    assert_clean(&e, "secreto");
    // Una carpeta llamada como un certificado tampoco vale.
    let folder = dir.path().join("carpeta.pfx");
    fs::create_dir(&folder).unwrap();
    let r = validate_spec(spec(vec![pdf, folder], invisible), &[]);
    assert_eq!(code(r), ErrorCode::Unsupported);
}

#[test]
fn certificate_password_is_never_echoed_nor_shown() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let pfx = dir.path().join("c.pfx");
    fs::write(&pfx, b"x").unwrap();
    for bad in [
        json!(98765432),
        json!(["secreto98765432"]),
        json!({"x": "secreto98765432"}),
    ] {
        let options = json!({"op": "digital_sign", "pfx_password": bad});
        let e = validate_spec(spec(vec![pdf.clone(), pfx.clone()], options), &[]).unwrap_err();
        assert_eq!(e.code, ErrorCode::Unsupported);
        assert_clean(&e, "secreto98765432");
        assert_clean(&e, "98765432");
    }
    let s = spec(vec![pdf, pfx], digital_sign(false));
    let text = format!("{s:?}");
    for secret in [PFX_PASSWORD, "Conforme", "Lima"] {
        assert!(!text.contains(secret), "{text}");
    }
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn digital_sign_job_signs_and_says_who_signed() {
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
    let pdf = dir.path().join("a.pdf");
    tiny_pdf(&pdf);
    let runner = DocopsRunner::new(&vendor, Arc::new(sp_pdf::test_service()));
    let ctx = JobCtx::for_test(CancelToken::new());
    let s = validate_spec(
        spec(vec![pdf.clone(), pfx_fixture()], digital_sign(false)),
        &[],
    )
    .unwrap();
    let out = runner.run(&s, &ctx).unwrap();
    assert_eq!(out.outputs.len(), 1);
    let name = out.outputs[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(name.contains("-firmado-digital"), "{name}");
    assert!(
        out.notices
            .iter()
            .any(|n| n.contains("Prueba Seraphin RSA 2048")),
        "{:?}",
        out.notices
    );
    for notice in &out.notices {
        assert!(
            !notice.contains(PFX_PASSWORD) && !notice.contains(".pfx"),
            "{notice}"
        );
    }
    fs::remove_file(&out.outputs[0]).unwrap();

    // Contraseña errónea: `Password`, sin repetirla y sin dejar archivo.
    let mut options = digital_sign(false);
    options["pfx_password"] = json!("secreto-erroneo-98765432");
    let s = validate_spec(spec(vec![pdf, pfx_fixture()], options), &[]).unwrap();
    let e = runner.run(&s, &ctx).unwrap_err();
    assert_eq!(e.code, ErrorCode::Password, "{e:?}");
    assert_clean(&e, "secreto-erroneo");
    let left: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(left.len(), 1, "quedó un archivo tras el error");
}

/// Lo que se retiene mientras dura la tarea son las imágenes (p. ej. una firma guardada), nunca
/// el `.pfx` de la firma digital.
#[test]
fn only_images_are_held_while_the_job_runs() {
    use seraphin_pdf_app_lib::docops::held_images;
    let (pdf, pfx, png) = (
        PathBuf::from(r"C:\a.pdf"),
        PathBuf::from(r"C:\c.pfx"),
        PathBuf::from(r"C:\m.png"),
    );
    let digital = spec(
        vec![pdf.clone(), pfx.clone(), png.clone()],
        digital_sign(true),
    );
    assert_eq!(held_images(&digital), std::slice::from_ref(&png));
    let invisible = spec(vec![pdf.clone(), pfx], json!({"op": "digital_sign"}));
    assert!(held_images(&invisible).is_empty());
    let edit = spec(
        vec![pdf.clone(), png.clone()],
        json!({"op": "edit", "items": []}),
    );
    assert_eq!(held_images(&edit), [png]);
    let organize = JobSpec {
        tool: "organize".into(),
        ..spec(vec![pdf.clone(), pdf], json!({}))
    };
    assert!(held_images(&organize).is_empty());
}
