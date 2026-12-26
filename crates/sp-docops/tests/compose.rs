//! Varias cosas en una sola copia: páginas, elementos y lo demás, encadenados sin dejar nada a
//! medias.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use common::{exec, exec_with, name, output, read, spec, write};
use serde_json::json;
use sp_core::{CancelToken, ErrorCode, JobCtx};
use sp_docops::DocOp;

fn compose(value: serde_json::Value) -> DocOp {
    serde_json::from_value(value).unwrap()
}

fn text(page: u32, text: &str) -> serde_json::Value {
    json!({"page": page, "element": {
        "type": "text", "at": {"x": 20, "y": 20, "w": 100, "h": 30}, "text": text, "size": 20, "color": "#000000"
    }})
}

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn pages_elements_and_numbers_in_one_copy() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = write(&dir.path().join("informe.pdf"), &spec(3));
    // Fuera la 2; la 3 delante; una en blanco; la 1 dos veces.
    let op = compose(json!({
        "op": "compose",
        "pages": [
            {"source": 0, "page": 3},
            {"blank": [300.0, 200.0]},
            {"source": 0, "page": 1},
            {"source": 0, "page": 1}
        ],
        "steps": [
            {"op": "edit", "items": [text(2, "NUEVO"), text(4, "DUP")]},
            {"op": "page_numbers", "position": "bottom_center", "margin": "medium", "format": "of_total"}
        ]
    }));

    let outcome = exec(&q, &op, &input, None).unwrap();

    let out = output(&outcome);
    assert_eq!(name(out), "informe-editado.pdf");
    let seen = read(out, None);
    assert_eq!(seen.text.len(), 4, "{seen:?}");
    assert!(seen.text[0].contains("pagina3"), "{seen:?}");
    assert!(
        seen.text[1].contains("NUEVO") && !seen.text[1].contains("pagina"),
        "{seen:?}"
    );
    assert!(
        seen.text[2].contains("pagina1") && !seen.text[2].contains("DUP"),
        "{seen:?}"
    );
    assert!(
        seen.text[3].contains("pagina1") && seen.text[3].contains("DUP"),
        "{seen:?}"
    );
    assert!(!seen.text.iter().any(|t| t.contains("pagina2")), "{seen:?}");
    // Los números cuentan las páginas nuevas.
    assert!(seen.text[3].contains("4 de 4"), "{seen:?}");
    // Solo queda la copia: nada de los pasos intermedios.
    assert_eq!(
        common::listing(dir.path()),
        ["informe-editado.pdf", "informe.pdf"]
    );
}

#[test]
fn one_step_alone_works_like_that_step() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = write(&dir.path().join("a.pdf"), &spec(2));
    let op =
        compose(json!({"op": "compose", "steps": [{"op": "edit", "items": [text(2, "SOLO")]}]}));

    let outcome = exec(&q, &op, &input, None).unwrap();

    let seen = read(output(&outcome), None);
    assert!(seen.text[1].contains("SOLO") && seen.text[1].contains("pagina2"));
    assert!(!seen.text[0].contains("SOLO"));
}

#[test]
fn encrypted_input_stays_protected() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let plain = write(&dir.path().join("plano.pdf"), &spec(3));
    let (user, owner) = ("abre ñ", "dueño");
    let locked = common::encrypt(&q, &plain, "cifrado.pdf", user, owner, &["--print=none"]);
    let op = compose(json!({
        "op": "compose",
        "pages": [{"source": 0, "page": 2}, {"source": 0, "page": 1}],
        "steps": [
            {"op": "edit", "items": [text(1, "UNO")]},
            {"op": "page_numbers", "position": "bottom_center", "margin": "medium", "format": "of_total"}
        ]
    }));

    let outcome = exec(&q, &op, &locked, Some(user)).unwrap();

    let out = output(&outcome);
    assert!(common::try_read(out, None).is_none());
    assert!(common::try_read(out, Some(owner)).is_some());
    let seen = read(out, Some(user));
    assert!(seen.encrypted);
    assert_eq!(seen.text.len(), 2);
    assert!(
        seen.text[0].contains("UNO") && seen.text[0].contains("pagina2"),
        "{seen:?}"
    );

    let error = exec(&q, &op, &locked, None).unwrap_err();
    assert_eq!(error.code, ErrorCode::Password);
}

#[test]
fn a_failing_step_leaves_nothing() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = write(&dir.path().join("a.pdf"), &spec(3));
    // Tras quitar una página quedan dos: la 3 ya no existe.
    let op = compose(json!({
        "op": "compose",
        "pages": [{"source": 0, "page": 1}, {"source": 0, "page": 2}],
        "steps": [
            {"op": "edit", "items": [text(1, "BIEN")]},
            {"op": "edit", "items": [text(3, "MAL")]}
        ]
    }));

    // `exec` comprueba que no aparece ningún archivo.
    let error = exec(&q, &op, &input, None).unwrap_err();

    assert_eq!(error.code, ErrorCode::Unsupported);
    assert!(error.detail.unwrap().contains("La página 3 no existe"));
}

#[test]
fn the_redaction_is_applied_at_the_end_over_everything_else() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = write(&dir.path().join("informe.pdf"), &spec(2));
    // Se escribe en la 1 y en la 2, y se redacta la 1 entera: también lo recién escrito.
    let op = compose(json!({
        "op": "compose",
        "steps": [
            {"op": "edit", "items": [text(1, "TAPADO"), text(2, "QUEDA")]},
            {"op": "apply_redactions", "keep_text": true,
             "areas": [{"page": 1, "at": {"x": 0, "y": 0, "w": 2000, "h": 2000}}]}
        ]
    }));

    let outcome = exec(&q, &op, &input, None).unwrap();

    let seen = read(output(&outcome), None);
    assert_eq!(seen.text.len(), 2, "{seen:?}");
    assert!(
        !seen.text[0].contains("TAPADO") && !seen.text[0].contains("pagina1"),
        "{seen:?}"
    );
    assert!(seen.text[1].contains("QUEDA"), "{seen:?}");
}

#[test]
fn rejects_what_it_cannot_chain() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = write(&dir.path().join("a.pdf"), &spec(1));
    for (what, value) in [
        ("nada", json!({"op": "compose", "steps": []})),
        (
            "páginas vacías",
            json!({"op": "compose", "pages": [], "steps": []}),
        ),
        (
            "proteger",
            json!({"op": "compose", "steps": [{"op": "protect", "new_password": "secreto123"}]}),
        ),
        (
            "otro compose",
            json!({"op": "compose", "steps": [{"op": "compose", "steps": [{"op": "edit", "items": [text(1, "a")]}]}]}),
        ),
        (
            "imagen que no hay",
            json!({"op": "compose", "steps": [{"op": "edit", "items": [text(1, "a")], "images": [0]}]}),
        ),
    ] {
        let error = exec(&q, &compose(value), &input, None).expect_err(what);
        assert_eq!(error.code, ErrorCode::Unsupported, "{what}");
        assert!(error.user_detail, "{what}");
    }
}

#[test]
fn cancelled_leaves_nothing() {
    let q = qpdf_or_skip!();
    let dir = dir();
    let input = write(&dir.path().join("a.pdf"), &spec(2));
    let op = compose(json!({"op": "compose", "steps": [{"op": "edit", "items": [text(1, "a")]}]}));
    let cancel = CancelToken::new();
    cancel.cancel();

    let error = exec_with(&q, &op, &input, None, &JobCtx::for_test(cancel)).unwrap_err();

    assert_eq!(error.code, ErrorCode::Cancelled);
}

#[test]
fn session_keeps_real_pdf_steps_private_until_delivery() {
    use sp_core::session::document::{Change, CheckPdf, Document};
    use sp_core::{JobOutcome, JobRunner, JobSpec, OutputTarget, SpResult};
    use std::sync::{Arc, Mutex};

    struct Engine(sp_organize::Qpdf);
    impl JobRunner for Engine {
        fn run(&self, job: &JobSpec, ctx: &JobCtx) -> SpResult<JobOutcome> {
            let request = sp_docops::Request {
                input: &job.inputs[0],
                password: None,
                images: &[],
                pdfium: common::pdfium(),
                certificate: None,
            };
            sp_docops::run(
                &self.0,
                &compose(job.options.clone()),
                &request,
                &job.output,
                ctx,
            )
        }
    }
    impl CheckPdf for Engine {
        fn check(&self, path: &std::path::Path) -> SpResult<()> {
            assert_eq!(read(path, None).text.len(), 3);
            Ok(())
        }
    }
    let engine = Arc::new(Engine(qpdf_or_skip!()));
    let dir = dir();
    let input = write(&dir.path().join("informe.pdf"), &spec(3));
    let before = std::fs::read(&input).unwrap();
    let doc = Arc::new(Mutex::new(Document::open(&input).unwrap()));
    let mut job = JobSpec {
        tool: "docops".into(),
        inputs: vec![],
        options: json!(null),
        output: OutputTarget::NextToInput,
    };
    let ctx = common::ctx();
    for op in [
        json!({"op":"edit", "items":[text(2,"SESION")]}),
        json!({"op":"page_numbers","position":"bottom_center","margin":"medium","format":"of_total"}),
    ] {
        let cursor = doc.lock().unwrap().cursor();
        job.inputs = vec![
            doc.lock()
                .unwrap()
                .resolve(&cursor.handle)
                .unwrap()
                .path()
                .to_owned(),
        ];
        job.options = op;
        let change = Change::apply(
            doc.clone(),
            cursor.status.revision,
            engine.clone(),
            engine.clone(),
        )
        .unwrap();
        assert!(change.run(&job, &ctx).unwrap().outputs.is_empty());
        assert_eq!(common::listing(dir.path()), ["informe.pdf"]);
        assert!(doc.lock().unwrap().resolve(&cursor.handle).is_err());
    }
    let rev = doc.lock().unwrap().cursor().status.revision;
    let earlier = doc.lock().unwrap().undo(rev).unwrap();
    assert!(!read(doc.lock().unwrap().current().unwrap().path(), None).text[1].contains("2 de 3"));
    doc.lock().unwrap().redo(earlier.status.revision).unwrap();
    let finish = Change::finish(doc.clone(), rev, dir.path().to_owned()).unwrap();
    let out = finish.run(&job, &ctx).unwrap();
    assert_eq!(out.outputs.len(), 1);
    assert_eq!(name(&out.outputs[0]), "informe-final.pdf");
    let pages = read(&out.outputs[0], None);
    assert!(pages.text[1].contains("SESION") && pages.text[1].contains("2 de 3"));
    assert_eq!(std::fs::read(input).unwrap(), before);
}
