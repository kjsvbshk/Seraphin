//! Proteger, desbloquear y aplanar contra el `qpdf.exe` real.
#![allow(clippy::unwrap_used)]

#[macro_use]
mod common;

use std::fs;
use std::path::Path;
use std::time::Duration;

use common::*;
use sp_core::{CancelToken, ErrorCode, JobCtx, JobOutcome, OutputTarget, SpResult};
use sp_docops::{DocOp, Level, Request};
use sp_organize::Qpdf;

const SIGNED: &str = "firma digital";
const OWNER: &str = "Para quitar las restricciones hace falta la contraseña de propietario.";
/// Espacios, comillas, `@`, `%`, `$`, `=`, barra invertida, acentos y japonés.
const HOSTILE: &str = r#" -a= "b' @%x$ ñÁ 日本 \ -- fin "#;

fn protect(password: &str) -> DocOp {
    DocOp::Protect {
        new_password: password.to_owned(),
    }
}

fn code(result: SpResult<JobOutcome>) -> ErrorCode {
    result.unwrap_err().code
}

fn field<'a>(value: &'a str, need_appearances: bool, drawn: Option<&'a str>) -> Spec<'a> {
    Spec {
        field: Some(Field {
            value,
            need_appearances,
            drawn,
        }),
        ..spec(2)
    }
}

/// Sin las comprobaciones de [`exec`], para entradas que no existen.
fn run(q: &Qpdf, op: &DocOp, input: &Path) -> SpResult<JobOutcome> {
    let request = Request {
        input,
        password: None,
        images: &[],
        pdfium: pdfium(),
        certificate: None,
    };
    sp_docops::run(q, op, &request, &OutputTarget::NextToInput, &ctx())
}

// --- Proteger ----------------------------------------------------------------------------------

#[test]
fn protect_then_opens_only_with_password() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("informe.pdf"), &spec(3));

    let outcome = exec(&q, &protect("secreto"), &a, None).unwrap();

    let out = output(&outcome);
    assert_eq!(name(out), "informe-protegido.pdf");
    assert!(outcome.notices.is_empty(), "{:?}", outcome.notices);
    assert!(try_read(out, None).is_none());
    assert!(try_read(out, Some("Secreto")).is_none());
    let opened = read(out, Some("secreto"));
    assert!(opened.encrypted);
    assert_eq!(opened.text, ["pagina1", "pagina2", "pagina3"]);
}

#[test]
fn protect_with_hostile_password() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &spec(1));
    let long = "a".repeat(127);

    for password in [
        HOSTILE,
        "@a.pdf",
        "--",
        "--bits=40",
        " ",
        "100% ‘ok’ €",
        &long,
    ] {
        let outcome = exec(&q, &protect(password), &a, None).unwrap();

        let out = output(&outcome);
        assert!(try_read(out, None).is_none());
        assert!(try_read(out, Some(password)).is_some(), "{password:?}");
        // Y se puede volver a quitar con esa misma contraseña.
        let unlocked = exec(&q, &DocOp::Unlock, out, Some(password)).unwrap();
        assert_eq!(read(output(&unlocked), None).text, ["pagina1"]);
        fs::remove_file(output(&unlocked)).unwrap();
        fs::remove_file(out).unwrap();
    }
}

#[test]
fn protect_rejects_newline_and_too_long() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &spec(1));
    let ascii = "a".repeat(128);
    // 64 «é» son 128 bytes.
    let accented = "é".repeat(64);

    for password in [
        "",
        "ab\ncd",
        "ab\r",
        "ab\0cd",
        "ab\u{1a}cd",
        "a\tb",
        &ascii,
        &accented,
    ] {
        // Antes de mirar siquiera el archivo.
        let error = run(&q, &protect(password), &tmp.path().join("no-existe.pdf")).unwrap_err();

        assert_eq!(error.code, ErrorCode::Unsupported, "{password:?}");
        assert!(error.user_detail);
        assert_eq!(
            code(exec(&q, &protect(password), &a, None)),
            ErrorCode::Unsupported
        );
    }
}

#[test]
fn protect_replaces_the_previous_password_only_with_permission() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let plain = write(&tmp.path().join("plano.pdf"), &spec(1));
    let both = encrypt(&q, &plain, "a.pdf", "usuario", "dueno", &["--print=none"]);
    let restricted = encrypt(&q, &plain, "r.pdf", "", "dueno", &["--print=none"]);

    for given in [None, Some("mal")] {
        assert_eq!(
            code(exec(&q, &protect("nueva"), &both, given)),
            ErrorCode::Password
        );
        // Proteger de nuevo no puede servir para quitar restricciones sin la de propietario.
        let error = exec(&q, &protect("nueva"), &restricted, given).unwrap_err();
        assert_eq!(error.code, ErrorCode::Password);
        assert_eq!(error.detail.as_deref(), Some(OWNER));
    }

    for (input, password) in [(&both, "usuario"), (&restricted, "dueno")] {
        let outcome = exec(&q, &protect("nueva"), input, Some(password)).unwrap();

        let out = output(&outcome);
        assert!(try_read(out, None).is_none());
        assert!(try_read(out, Some(password)).is_none());
        assert!(try_read(out, Some("nueva")).is_some());
    }
}

// --- Desbloquear -------------------------------------------------------------------------------

#[test]
fn unlock_removes_password() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let plain = write(
        &tmp.path().join("plano.pdf"),
        &Spec {
            links: true,
            ..spec(2)
        },
    );
    let a = encrypt(&q, &plain, "a.pdf", "usuario", "dueno", &[]);

    for password in ["usuario", "dueno"] {
        let outcome = exec(&q, &DocOp::Unlock, &a, Some(password)).unwrap();

        let out = output(&outcome);
        assert_eq!(name(out), "a-desbloqueado.pdf");
        let opened = read(out, None);
        assert!(!opened.encrypted);
        assert_eq!(opened.text, ["pagina1", "pagina2"]);
        assert_eq!(opened.links, ["https://example.invalid/x", "page2"]);
        fs::remove_file(out).unwrap();
    }
}

#[test]
fn unlock_unencrypted_is_rejected() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &spec(1));

    for password in [None, Some("x")] {
        let error = exec(&q, &DocOp::Unlock, &a, password).unwrap_err();

        assert_eq!(error.code, ErrorCode::Unsupported);
        assert_eq!(error.detail.as_deref(), Some("Este PDF no está protegido."));
        assert!(error.user_detail);
    }
}

#[test]
fn unlock_wrong_password() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let plain = write(&tmp.path().join("plano.pdf"), &spec(1));
    let a = encrypt(&q, &plain, "a.pdf", "usuario", "dueno", &[]);

    for password in [
        None,
        Some(""),
        Some("mal"),
        // Ni recortada en el salto de línea ni en el ^Z vale como la buena.
        Some("usuario\nx"),
        Some("usuario\u{1a}"),
    ] {
        assert_eq!(
            code(exec(&q, &DocOp::Unlock, &a, password)),
            ErrorCode::Password,
            "{password:?}"
        );
    }
}

#[test]
fn unlock_owner_only_requires_owner_password() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let plain = write(&tmp.path().join("plano.pdf"), &spec(1));
    let a = encrypt(&q, &plain, "a.pdf", "", "dueno", &["--extract=n"]);

    for password in [None, Some(""), Some("mal")] {
        let error = exec(&q, &DocOp::Unlock, &a, password).unwrap_err();

        assert_eq!(error.code, ErrorCode::Password, "{password:?}");
        assert_eq!(error.detail.as_deref(), Some(OWNER));
        assert!(error.user_detail);
    }
    let outcome = exec(&q, &DocOp::Unlock, &a, Some("dueno")).unwrap();
    assert!(!read(output(&outcome), None).encrypted);
}

// --- Aplanar -----------------------------------------------------------------------------------

#[test]
fn flatten_keeps_accented_field_value() {
    let q = qpdf_or_skip!();
    let value = "José Ñandú ¿qué? € “sí” — œ 日本";
    let cases = [
        ("pide apariencias", field(value, true, None)),
        ("apariencia vieja", field(value, true, Some("VIEJA"))),
        ("sin apariencia", field(value, false, None)),
    ];
    for (label, case) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let a = write(&tmp.path().join("a.pdf"), &case);

        let outcome = exec(&q, &DocOp::Flatten, &a, None).unwrap();

        let out = output(&outcome);
        assert_eq!(name(out), "a-aplanado.pdf");
        assert!(outcome.notices.is_empty(), "{:?}", outcome.notices);
        let opened = read(out, None);
        for word in ["José", "Ñandú", "¿qué?", "€", "“sí”", "—", "œ", "日本"] {
            assert!(
                opened.text[0].contains(word),
                "{label}: {:?}",
                opened.text[0]
            );
        }
        assert!(!opened.text[0].contains("VIEJA"), "{label}");
        assert_eq!(opened.annotations, 0, "{label}");
        assert!(ink_in_field(out) > 100, "{label}: el valor no se ve");
        assert!(!has_form(out), "{label}");
    }
}

/// Sin `/NeedAppearances`, lo que se veía es la apariencia que trae el campo.
#[test]
fn flatten_keeps_the_drawn_appearance() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &field("dato", false, Some("DIBUJADO")),
    );

    let outcome = exec(&q, &DocOp::Flatten, &a, None).unwrap();

    let opened = read(output(&outcome), None);
    assert!(opened.text[0].contains("DIBUJADO"), "{:?}", opened.text);
    assert_eq!(opened.annotations, 0);
}

#[test]
fn flatten_keeps_links() {
    let q = qpdf_or_skip!();
    for with_appearance in [false, true] {
        for with_field in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let base = if with_field {
                field("Begoña", true, None)
            } else {
                spec(2)
            };
            let a = write(
                &tmp.path().join("a.pdf"),
                &Spec {
                    links: true,
                    link_with_appearance: with_appearance,
                    bookmark: true,
                    attachment: true,
                    ..base
                },
            );

            let outcome = exec(&q, &DocOp::Flatten, &a, None).unwrap();

            let out = output(&outcome);
            let opened = read(out, None);
            assert_eq!(opened.links, ["https://example.invalid/x", "page2"]);
            assert_eq!(opened.annotations, 2);
            assert!(!opened.text[0].contains("enlace"));
            let doc = lopdf::Document::load(out).unwrap();
            assert!(doc.catalog().unwrap().has(b"Outlines"));
            assert!(doc.catalog().unwrap().has(b"Names"));
        }
    }
}

#[test]
fn flatten_keeps_encryption() {
    let q = qpdf_or_skip!();
    for with_field in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let case = if with_field {
            field("Begoña", true, None)
        } else {
            spec(2)
        };
        let plain = write(&tmp.path().join("plano.pdf"), &case);
        let both = encrypt(&q, &plain, "a.pdf", "usuario", "dueno", &["--print=none"]);
        let restricted = encrypt(&q, &plain, "r.pdf", "", "dueno", &["--extract=n"]);

        for given in [None, Some("mal")] {
            assert_eq!(
                code(exec(&q, &DocOp::Flatten, &both, given)),
                ErrorCode::Password
            );
        }

        for (input, password) in [
            (&both, Some("usuario")),
            (&both, Some("dueno")),
            (&restricted, None),
            (&restricted, Some("dueno")),
        ] {
            let outcome = exec(&q, &DocOp::Flatten, input, password).unwrap();

            let out = output(&outcome);
            // Las mismas contraseñas y permisos que el original.
            for given in [None, Some("usuario"), Some("dueno")] {
                assert_eq!(
                    try_read(out, given).is_some(),
                    try_read(input, given).is_some(),
                    "{given:?}"
                );
            }
            assert!(read(out, Some("dueno")).encrypted);
            assert_eq!(permissions(&q, out), permissions(&q, input));
            if with_field {
                assert!(read(out, Some("dueno")).text[0].contains("Begoña"));
            }
            fs::remove_file(out).unwrap();
        }
    }
}

/// Cifrado antiguo (RC4) y contraseñas con caracteres que no son ASCII.
#[test]
fn flatten_keeps_legacy_encryption() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let plain = write(&tmp.path().join("plano.pdf"), &field("Begoña", true, None));
    let old = tmp.path().join("a.pdf");
    let args = [
        "--allow-weak-crypto",
        "--encrypt",
        "--user-password=clañe",
        "--owner-password=dueño",
        "--bits=128",
        "--use-aes=n",
        "--",
        plain.to_str().unwrap(),
        old.to_str().unwrap(),
    ]
    .map(str::to_owned);
    q.run(&args, &ctx()).unwrap();

    let outcome = exec(&q, &DocOp::Flatten, &old, Some("clañe")).unwrap();

    let out = output(&outcome);
    assert!(try_read(out, None).is_none());
    let args = [
        "--password=dueño".to_owned(),
        "--json=2".to_owned(),
        "--json-key=encrypt".to_owned(),
        out.to_str().unwrap().to_owned(),
    ];
    let report = q.run(&args, &ctx()).unwrap().stdout;
    assert!(
        report.contains(r#""ownerpasswordmatched": true"#),
        "{report}"
    );
    assert!(report.contains(r#""method": "RC4""#), "{report}");
    let opened = exec(&q, &DocOp::Unlock, out, Some("clañe")).unwrap();
    assert!(read(output(&opened), None).text[0].contains("Begoña"));
}

/// La clave `encrypt` del informe de qpdf, abriendo como propietario.
fn permissions(q: &Qpdf, path: &Path) -> String {
    let args = [
        "--password=dueno".to_owned(),
        "--json=2".to_owned(),
        "--json-key=encrypt".to_owned(),
        path.to_str().unwrap().to_owned(),
    ];
    q.run(&args, &ctx()).unwrap().stdout
}

fn has_form(path: &Path) -> bool {
    lopdf::Document::load(path)
        .unwrap()
        .catalog()
        .unwrap()
        .has(b"AcroForm")
}

// --- Común -------------------------------------------------------------------------------------

#[test]
fn signed_input_warns() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let signed = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            signed: true,
            ..spec(1)
        },
    );
    let locked = encrypt(&q, &signed, "c.pdf", "usuario", "dueno", &[]);

    for (op, input, password) in [
        (protect("nueva"), &signed, None),
        (DocOp::Flatten, &signed, None),
        (DocOp::Flatten, &locked, Some("usuario")),
        (DocOp::Unlock, &locked, Some("usuario")),
    ] {
        let outcome = exec(&q, &op, input, password).unwrap();

        assert_eq!(outcome.notices.len(), 1, "{op:?}: {:?}", outcome.notices);
        assert!(outcome.notices[0].contains(SIGNED));
    }
}

#[test]
fn debug_never_prints_password() {
    let op = protect("clave-muy-secreta");
    let request = Request {
        input: Path::new("a.pdf"),
        password: Some("otra-secreta"),
        images: &[],
        pdfium: pdfium(),
        certificate: None,
    };

    let text = format!("{op:?} {op:#?} {request:?} {request:#?}");

    assert!(!text.contains("secreta"), "{text}");
}

#[test]
fn errors_never_contain_password() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let plain = write(&tmp.path().join("plano.pdf"), &spec(1));
    let locked = encrypt(&q, &plain, "a.pdf", "usuario", "dueno", &[]);
    let broken = tmp.path().join("roto.pdf");
    fs::write(&broken, "esto no es un PDF").unwrap();
    let too_long = "MARCA".repeat(30);

    let results = [
        exec(&q, &protect("MARCA\nx"), &plain, None),
        exec(&q, &protect(&too_long), &plain, None),
        exec(&q, &protect("MARCA"), &broken, Some("MARCA")),
        exec(&q, &protect("MARCA"), &locked, Some("MARCA-mal")),
        exec(&q, &DocOp::Unlock, &locked, Some("MARCA-mal")),
        exec(&q, &DocOp::Unlock, &plain, Some("MARCA")),
        exec(&q, &DocOp::Flatten, &broken, Some("MARCA")),
    ];

    for result in results {
        let error = result.unwrap_err();
        let text = format!(
            "{error} {error:?} {}",
            serde_json::to_string(&error).unwrap()
        );
        assert!(!text.contains("MARCA"), "{text}");
    }
}

#[test]
fn cancel_leaves_no_output() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &field("dato", true, None));
    let cancelled = CancelToken::new();
    cancelled.cancel();

    for op in [protect("x"), DocOp::Flatten] {
        let ctx = JobCtx::for_test(cancelled.clone());
        assert_eq!(
            code(exec_with(&q, &op, &a, None, &ctx)),
            ErrorCode::Cancelled
        );

        let late = JobCtx::for_test_with_timeout(CancelToken::new(), Duration::ZERO);
        assert_eq!(
            code(exec_with(&q, &op, &a, None, &late)),
            ErrorCode::Timeout
        );
    }
    assert_eq!(listing(tmp.path()), ["a.pdf"]);
}

#[test]
fn never_overwrites() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &spec(1));
    let taken = tmp.path().join("a-protegido.pdf");
    fs::write(&taken, "no me toques").unwrap();

    let first = exec(&q, &protect("x"), &a, None).unwrap();
    let second = exec(&q, &protect("x"), &a, None).unwrap();

    assert_eq!(name(output(&first)), "a-protegido (2).pdf");
    assert_eq!(name(output(&second)), "a-protegido (3).pdf");
    assert_eq!(fs::read_to_string(&taken).unwrap(), "no me toques");
}

#[test]
fn later_operations_are_not_available_yet() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &spec(1));
    let op = DocOp::Compress {
        level: Level::Normal,
    };

    assert_eq!(code(exec(&q, &op, &a, None)), ErrorCode::Unsupported);
}

#[test]
fn damaged_and_missing_inputs() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let broken = tmp.path().join("roto.pdf");
    fs::write(&broken, "esto no es un PDF").unwrap();

    assert_eq!(
        code(exec(&q, &DocOp::Flatten, &broken, None)),
        ErrorCode::CorruptPdf
    );
    let error = run(&q, &DocOp::Flatten, &tmp.path().join("no-existe.pdf")).unwrap_err();
    assert_eq!(error.code, ErrorCode::Io);
}
