/// Comandos propios: con un manifiesto de app, cada uno exige su permiso `allow-<comando>` en la
/// capability (sin esto, Tauri permite todos los comandos de la app a cualquier ventana).
const COMMANDS: &[&str] = &[
    "open_document",
    "close_document",
    "submit_job",
    "cancel_job",
    "reveal_in_folder",
    "open_path",
    "image_thumbnail",
    "take_pending_files",
    "get_capabilities",
    "refresh_engines",
    "text_status",
    "ocr_languages",
    "import_ocr_language",
    "remove_ocr_language",
    "save_signature_image",
    "clean_signature_photo",
    "list_form_fields",
    "list_annotations",
    "page_text_rects",
    "page_text",
    "page_blocks",
    "set_unsaved_changes",
    "close_discarding_changes",
];

fn main() {
    // Los ejecutables de prueba que levantan una ventana real (tests/print_html.rs) necesitan el
    // manifiesto de Common Controls v6; si no, Windows no los carga (ENTRYPOINT_NOT_FOUND).
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("test.manifest");
        println!("cargo:rerun-if-changed=test.manifest");
        println!("cargo:rustc-link-arg-tests=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-tests=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
    refuse_crash_dumps();
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run tauri-build");
}

/// LibreOffice deja volcados de memoria (`*.dmp`) en su carpeta si se cae (p. ej. durante las
/// pruebas). Pueden contener documentos: una compilación de publicación no sigue con ellos.
fn refuse_crash_dumps() {
    // En macOS el programa está dentro de LibreOffice.app (el recorte ya borra los *.dmp).
    let program = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../vendor/libreoffice")
        .join(if cfg!(target_os = "macos") {
            "LibreOffice.app/Contents/MacOS"
        } else {
            "program"
        });
    println!("cargo:rerun-if-changed={}", program.display());
    if !std::env::var("PROFILE").is_ok_and(|profile| profile == "release") {
        return;
    }
    let dumps = std::fs::read_dir(&program).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("dmp"))
            })
            .count()
    });
    assert!(
        dumps == 0,
        "hay {dumps} volcados de fallos (*.dmp) en vendor/libreoffice/program que se empaquetarían: ejecuta scripts/fetch-libreoffice.ps1 -TrimOnly"
    );
}
