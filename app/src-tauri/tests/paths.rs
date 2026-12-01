#![allow(clippy::unwrap_used)]

use seraphin_pdf_app_lib::commands::validate_input_path;
use sp_convert::Format;
use sp_core::ErrorCode;
use std::fs;
use std::path::Path;

fn code(r: sp_core::SpResult<std::path::PathBuf>) -> ErrorCode {
    r.unwrap_err().code
}

#[test]
fn accepts_existing_pdf_and_returns_canonical_path() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.PDF");
    fs::write(&pdf, b"%PDF-1.4").unwrap();
    let got = validate_input_path(&pdf, &[Format::Pdf]).unwrap();
    assert!(got.is_absolute());
    assert!(
        !got.to_string_lossy().starts_with(r"\\?\"),
        "sin prefijo verbatim"
    );
    assert!(got.is_file());
}

#[test]
fn rejects_missing_directory_wrong_extension_and_traversal() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        code(validate_input_path(
            &dir.path().join("nada.pdf"),
            &[Format::Pdf]
        )),
        ErrorCode::Unsupported
    );
    // Una carpeta, aunque se llame como un PDF.
    let folder = dir.path().join("carpeta.pdf");
    fs::create_dir(&folder).unwrap();
    assert_eq!(
        code(validate_input_path(&folder, &[Format::Pdf])),
        ErrorCode::Unsupported
    );
    // Extensión no permitida.
    let txt = dir.path().join("a.txt");
    fs::write(&txt, b"x").unwrap();
    assert_eq!(
        code(validate_input_path(&txt, &[Format::Pdf])),
        ErrorCode::Unsupported
    );
    // Traversal inexistente.
    assert_eq!(
        code(validate_input_path(
            Path::new(r"C:\x\..\..\Windows\System32\cmd.exe"),
            &[Format::Pdf]
        )),
        ErrorCode::Unsupported
    );
    // Traversal que sí existe: la extensión se comprueba tras canonicalizar.
    let sneaky = dir
        .path()
        .join("..")
        .join("..")
        .join("Windows")
        .join("System32")
        .join("cmd.exe");
    assert_eq!(
        code(validate_input_path(&sneaky, &[Format::Pdf])),
        ErrorCode::Unsupported
    );
    let real = Path::new(r"C:\Windows\System32\..\System32\cmd.exe");
    assert_eq!(
        code(validate_input_path(real, &[Format::Pdf])),
        ErrorCode::Unsupported
    );
}

#[test]
fn rejects_unc_paths() {
    for p in [
        r"\\servidor\recurso\a.pdf",
        r"//servidor/recurso/a.pdf",
        r"\\?\UNC\servidor\recurso\a.pdf",
        r"\\localhost\C$\Windows\a.pdf",
    ] {
        assert_eq!(
            code(validate_input_path(Path::new(p), &[Format::Pdf])),
            ErrorCode::Unsupported,
            "{p}"
        );
    }
}

mod spec {
    use super::*;
    use seraphin_pdf_app_lib::commands::{PathAllowlist, validate_spec};
    use sp_core::{JobSpec, OutputTarget};

    fn spec(inputs: Vec<std::path::PathBuf>, options: serde_json::Value) -> JobSpec {
        JobSpec {
            tool: "convert".into(),
            inputs,
            options,
            output: OutputTarget::NextToInput,
        }
    }

    #[test]
    fn submit_validates_every_input_and_strips_reserved_options() {
        let dir = tempfile::tempdir().unwrap();
        let pdf = dir.path().join("a.pdf");
        fs::write(&pdf, b"%PDF").unwrap();
        let exe = dir.path().join("b.exe");
        fs::write(&exe, b"MZ").unwrap();
        let srcs = [Format::Pdf];

        let ok = validate_spec(
            spec(
                vec![pdf.clone()],
                serde_json::json!({"to": "png", "inputs": ["C:/secreto.pdf"]}),
            ),
            &srcs,
        )
        .unwrap();
        assert!(ok.options.get("inputs").is_none());
        assert_eq!(ok.options["to"], "png");

        // Una sola entrada mala invalida toda la tarea.
        assert!(
            validate_spec(spec(vec![pdf.clone(), exe], serde_json::Value::Null), &srcs).is_err()
        );
        assert!(validate_spec(spec(vec![], serde_json::Value::Null), &srcs).is_err());
        assert!(validate_spec(spec(vec![pdf.clone()], serde_json::json!([1])), &srcs).is_err());
        let mut bad_tool = spec(vec![pdf.clone()], serde_json::Value::Null);
        bad_tool.tool = "shell".into();
        assert!(validate_spec(bad_tool, &srcs).is_err());
        let mut unc_out = spec(vec![pdf.clone()], serde_json::Value::Null);
        unc_out.output = OutputTarget::Folder("//servidor/x".into());
        assert!(validate_spec(unc_out, &srcs).is_err());
        let mut file_out = spec(vec![pdf.clone()], serde_json::Value::Null);
        file_out.output = OutputTarget::Folder(pdf);
        assert!(validate_spec(file_out, &srcs).is_err());
    }

    #[test]
    fn allowlist_only_admits_registered_canonical_paths() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.pdf");
        let b = dir.path().join("b.pdf");
        fs::write(&a, b"x").unwrap();
        fs::write(&b, b"x").unwrap();
        let list = PathAllowlist::default();
        assert!(list.check(&a).is_err());
        list.allow_existing(&a);
        assert!(list.check(&a).is_ok());
        assert!(list.check(&b).is_err());
        // Un rodeo con `..` resuelve a la misma ruta canónica.
        let dotted = dir.path().join("x").join("..").join("a.pdf");
        fs::create_dir(dir.path().join("x")).unwrap();
        assert!(list.check(&dotted).is_ok());
        assert!(list.check(&dir.path().join("nada.pdf")).is_err());
    }
}

#[test]
fn vendor_dir_prefers_packaged_resources() {
    let res = tempfile::tempdir().unwrap();
    fs::create_dir(res.path().join("pdfium")).unwrap();
    let got = seraphin_pdf_app_lib::resolve_vendor_dir(res.path(), "pdfium", "pdfium/bin");
    assert_eq!(got, res.path().join("pdfium"));
    // Sin recurso empaquetado, en depuración cae a vendor/ del repositorio.
    let none = tempfile::tempdir().unwrap();
    #[cfg(debug_assertions)]
    {
        let dev = seraphin_pdf_app_lib::resolve_vendor_dir(none.path(), "pdfium", "pdfium/bin");
        use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
        assert!(
            dev.join(format!("{DLL_PREFIX}pdfium{DLL_SUFFIX}"))
                .is_file()
        );
    }
    #[cfg(not(debug_assertions))]
    let _ = none;
}

mod shape {
    use seraphin_pdf_app_lib::commands::{PathAllowlist, is_local_disk_path};
    use std::path::Path;

    #[cfg(windows)]
    #[test]
    fn only_absolute_local_disk_paths_pass() {
        for ok in [r"C:\a\b.pdf", r"c:\a.pdf", r"D:\x\..\y.pdf", "C:/a/b.pdf"] {
            assert!(is_local_disk_path(Path::new(ok)), "{ok}");
        }
        for bad in [
            r"\\srv\share\a.pdf",
            "//srv/share/a.pdf",
            r"/\srv\share\a.pdf",
            r"\/srv/share/a.pdf",
            r"\\?\UNC\srv\share\a.pdf",
            r"\\?\C:\a.pdf",
            r"\\.\pipe\x",
            r"\\.\C:\a.pdf",
            r"a.pdf",
            r"..\a.pdf",
            r"\a.pdf",
            "/a.pdf",
            r"C:foo.pdf",
            r"C:",
            "",
        ] {
            assert!(!is_local_disk_path(Path::new(bad)), "{bad}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn allowlist_check_rejects_network_shapes_before_touching_disk() {
        let list = PathAllowlist::default();
        for bad in [r"/\srv\share\a.pdf", r"\\srv\share\a.pdf", r"\\.\pipe\x"] {
            list.allow_existing(Path::new(bad));
            assert!(list.check(Path::new(bad)).is_err(), "{bad}");
        }
    }

    /// Unix: rutas absolutas, salvo `/net` y `/Network` (montaje automático de red en macOS),
    /// rechazadas por su forma: no se consulta el disco.
    #[cfg(unix)]
    #[test]
    fn unix_absolute_paths_pass_except_automounted_network_ones() {
        for ok in ["/Users/a/b.pdf", "/tmp/x/../y.pdf", "/Volumes/USB/a.pdf"] {
            assert!(is_local_disk_path(Path::new(ok)), "{ok}");
        }
        for bad in [
            "/net/seraphin-no-such-host/a.pdf",
            "/Network/Servers/seraphin-no-such-host/a.pdf",
            "/NET/seraphin-no-such-host/a.pdf",
            "/tmp/../net/seraphin-no-such-host/a.pdf",
            "a.pdf",
            "../a.pdf",
            "",
        ] {
            assert!(!is_local_disk_path(Path::new(bad)), "{bad}");
        }
        let list = PathAllowlist::default();
        let t0 = std::time::Instant::now();
        for bad in ["/net/seraphin-no-such-host/a.pdf", "/Network/x/a.pdf"] {
            list.allow_existing(Path::new(bad));
            assert!(list.check(Path::new(bad)).is_err(), "{bad}");
        }
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(2),
            "no debe consultar la red"
        );
    }

    #[test]
    fn closing_a_document_revokes_its_path_unless_also_an_output() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.pdf");
        let g = dir.path().join("b.pdf");
        std::fs::write(&f, b"x").unwrap();
        std::fs::write(&g, b"x").unwrap();
        let (cf, cg) = (
            dunce::canonicalize(&f).unwrap(),
            dunce::canonicalize(&g).unwrap(),
        );
        let list = PathAllowlist::default();
        list.allow_doc("d1", cf.clone());
        list.allow_doc("d2", cf);
        list.allow_doc("d3", cg);
        assert!(list.check(&f).is_ok());
        list.release_doc("d1");
        assert!(list.check(&f).is_ok(), "sigue abierto como d2");
        list.release_doc("d2");
        assert!(list.check(&f).is_err());
        list.allow_existing(&g);
        list.release_doc("d3");
        assert!(list.check(&g).is_ok(), "también es salida de tarea");
    }
}

/// Más de 260 caracteres: `canonicalize` devuelve `\\?\C:\...` (VerbatimDisk) y debe aceptarse.
#[cfg(windows)]
#[test]
fn accepts_paths_longer_than_260_chars() {
    let dir = tempfile::tempdir().unwrap();
    let mut deep = dir.path().to_path_buf();
    while deep.as_os_str().len() < 280 {
        deep.push("carpeta-con-nombre-largo-0123456789");
    }
    // El prefijo `\\?\` desactiva el límite de 260 al crear el fixture.
    let verbatim = std::path::PathBuf::from(format!(r"\\?\{}", deep.display()));
    fs::create_dir_all(&verbatim).unwrap();
    let pdf = deep.join("largo.pdf");
    fs::write(format!(r"\\?\{}", pdf.display()), b"%PDF-1.4").unwrap();
    assert!(pdf.as_os_str().len() > 260);

    let got = validate_input_path(&pdf, &[Format::Pdf]).unwrap();
    assert!(got.is_file());
    assert!(got.to_string_lossy().starts_with(r"\\?\"), "{got:?}");
    // La comprobación previa al disco sigue siendo estricta: la forma `\\?\` no se acepta de entrada.
    assert_eq!(
        code(validate_input_path(
            Path::new(&format!(r"\\?\{}", pdf.display())),
            &[Format::Pdf]
        )),
        ErrorCode::Unsupported
    );
}

#[cfg(windows)]
#[test]
fn canonical_shape_accepts_verbatim_disk_only() {
    use seraphin_pdf_app_lib::commands::is_canonical_local_disk_path as f;
    assert!(f(Path::new(r"C:\a\b.pdf")));
    assert!(f(Path::new(r"\\?\C:\a\b.pdf")));
    assert!(!f(Path::new(r"\\?\UNC\srv\share\a.pdf")));
    assert!(!f(Path::new(r"\\srv\share\a.pdf")));
    assert!(!f(Path::new(r"\\.\C:\a.pdf")));
    assert!(!f(Path::new(r"C:a.pdf")));
}

/// Unix: rutas largas (no hay límite de 260) y, ya canonicalizadas, en un montaje local.
#[cfg(unix)]
#[test]
fn unix_long_paths_are_accepted_and_canonical_ones_are_on_a_local_mount() {
    use seraphin_pdf_app_lib::commands::is_canonical_local_disk_path as f;
    let dir = tempfile::tempdir().unwrap();
    let mut deep = dir.path().to_path_buf();
    while deep.as_os_str().len() < 300 {
        deep.push("carpeta-con-nombre-largo-0123456789");
    }
    fs::create_dir_all(&deep).unwrap();
    let pdf = deep.join("largo.pdf");
    fs::write(&pdf, b"%PDF-1.4").unwrap();
    let got = validate_input_path(&pdf, &[Format::Pdf]).unwrap();
    assert!(got.is_file());
    assert!(f(&got), "{got:?}");
    assert!(!f(Path::new("/net/seraphin-no-such-host/a.pdf")));
}
