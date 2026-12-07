//! La firma generada en la interfaz: solo un PNG de verdad, dentro de los topes, escrito en una
//! carpeta temporal propia y sin que sus datos salgan en ningún error.
#![allow(clippy::unwrap_used)]

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::{DynamicImage, ImageFormat, RgbaImage};
use seraphin_pdf_app_lib::signature::{
    MAX_BASE64, MAX_BYTES, MAX_KEPT, MAX_SIDE, PREFIX, SignatureStore,
};
use sp_core::{ErrorCode, SpResult};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

fn encoded(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let img = DynamicImage::ImageRgba8(RgbaImage::new(width, height));
    if format == ImageFormat::Jpeg {
        img.to_rgb8().write_to(&mut out, format).unwrap();
    } else {
        img.write_to(&mut out, format).unwrap();
    }
    out.into_inner()
}

fn entries(dir: &Path) -> usize {
    fs::read_dir(dir).unwrap().count()
}

fn refused(r: SpResult<PathBuf>, code: ErrorCode, sent: &str) {
    let e = r.expect_err("debía fallar");
    assert_eq!(e.code, code, "{e:?}");
    let shown = format!("{e:?} {e}");
    let sample: String = sent.chars().take(24).collect();
    assert!(sample.len() < 8 || !shown.contains(&sample), "{shown}");
}

#[test]
fn save_signature_rejects_non_png_and_oversize() {
    let dir = tempfile::tempdir().unwrap();
    let store = SignatureStore::new(dir.path().to_path_buf());
    let png = encoded(30, 10, ImageFormat::Png);
    for bad in [
        String::new(),
        "esto no es base64 !!".to_owned(),
        format!("data:image/png;base64,{}", STANDARD.encode(&png)),
        STANDARD.encode(b"no soy una imagen"),
        STANDARD.encode(encoded(30, 10, ImageFormat::Jpeg)),
        // PNG cortado: la cabecera dice que lo es, pero no se puede decodificar.
        STANDARD.encode(&png[..png.len() / 2]),
    ] {
        refused(store.save(&bad), ErrorCode::Unsupported, &bad);
    }
    // Demasiado ancha o alta.
    for (w, h) in [(MAX_SIDE + 1, 1), (1, MAX_SIDE + 1)] {
        let big = STANDARD.encode(encoded(w, h, ImageFormat::Png));
        refused(store.save(&big), ErrorCode::TooLarge, &big);
    }
    // El texto demasiado largo se rechaza sin decodificarlo (ni siquiera es base64).
    let long = "!".repeat(MAX_BASE64 + 1);
    refused(store.save(&long), ErrorCode::TooLarge, &long);
    // Cabe como texto pero pasa de 4 MB ya decodificado.
    let heavy = STANDARD.encode(vec![0u8; MAX_BYTES + 1]);
    assert!(heavy.len() <= MAX_BASE64);
    refused(store.save(&heavy), ErrorCode::TooLarge, &heavy);
    assert_eq!(entries(dir.path()), 0, "no debe quedar nada");
}

#[test]
fn save_signature_writes_only_in_its_own_new_folder() {
    let dir = tempfile::tempdir().unwrap();
    let store = SignatureStore::new(dir.path().to_path_buf());
    let png = encoded(MAX_SIDE, 2, ImageFormat::Png);
    let sent = STANDARD.encode(&png);
    let first = store.save(&sent).unwrap();
    // La misma firma otra vez no deja otra copia.
    assert_eq!(store.save(&sent).unwrap(), first);
    assert_eq!(entries(dir.path()), 1);
    // Si su archivo ya no es el que se escribió, se escribe de nuevo.
    fs::write(&first, b"otra cosa").unwrap();
    let rewritten = store.save(&sent).unwrap();
    assert_ne!(rewritten, first);
    let other = encoded(5, 5, ImageFormat::Png);
    let second = store.save(&STANDARD.encode(&other)).unwrap();
    assert_ne!(second, rewritten);
    for (path, png) in [(&rewritten, &png), (&second, &other)] {
        let folder = path.parent().unwrap();
        assert_eq!(folder.parent().unwrap(), dir.path());
        let name = folder.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with(&format!("{PREFIX}-")), "{name}");
        assert_eq!(path.file_name().unwrap(), "firma.png");
        assert_eq!(&fs::read(path).unwrap(), png);
        assert_eq!(entries(folder), 1);
    }
    store.clear();
    assert_eq!(entries(dir.path()), 0);
}

// Un PDF admite hasta 50 imágenes: todas las firmas de una tarea tienen que seguir estando.
const _: () = assert!(MAX_KEPT >= 50);

#[test]
fn old_signatures_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let store = SignatureStore::new(dir.path().to_path_buf());
    // Distintas: una repetida no ocupa sitio.
    let sent = |i: u32| STANDARD.encode(encoded(i, 2, ImageFormat::Png));
    let first = store.save(&sent(1)).unwrap();
    let second = store.save(&sent(2)).unwrap();
    for i in 3..=u32::try_from(MAX_KEPT).unwrap() {
        store.save(&sent(i)).unwrap();
    }
    // Volver a usar la primera la deja como la más reciente.
    assert_eq!(store.save(&sent(1)).unwrap(), first);
    store
        .save(&sent(u32::try_from(MAX_KEPT).unwrap() + 1))
        .unwrap();
    assert!(first.exists());
    assert!(!second.exists());
    assert_eq!(entries(dir.path()), MAX_KEPT);
    drop(store);
    assert_eq!(entries(dir.path()), 0);
}

#[test]
fn signatures_of_live_jobs_are_not_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let store = SignatureStore::new(dir.path().to_path_buf());
    let sent = |i: u32| STANDARD.encode(encoded(i, 2, ImageFormat::Png));
    let held = store.save(&sent(1)).unwrap();
    // Una tarea en cola la lleva (con el PDF, que no es de aquí).
    store.hold("tarea-1", &[PathBuf::from("C:/doc.pdf"), held.clone()]);
    let second = store.save(&sent(2)).unwrap();
    let kept = u32::try_from(MAX_KEPT).unwrap();
    for i in 3..=kept + 1 {
        store.save(&sent(i)).unwrap();
    }
    assert!(held.exists(), "se borró la firma de una tarea viva");
    assert!(!second.exists());
    assert_eq!(entries(dir.path()), MAX_KEPT);
    // Terminada la tarea, vuelve a ser la más antigua.
    store.release("tarea-1");
    store.save(&sent(kept + 2)).unwrap();
    assert!(!held.exists());
    assert_eq!(entries(dir.path()), MAX_KEPT);
}

#[test]
fn signature_prefix_is_swept_at_startup() {
    assert!(seraphin_pdf_app_lib::DOCUMENT_TEMP_PREFIXES.contains(&PREFIX));
}

// --- Firma desde una foto ------------------------------------------------------------------------

/// Papel gris claro con un trazo oscuro en medio.
fn photo(path: &Path, format: ImageFormat) {
    let img = RgbaImage::from_fn(300, 200, |x, y| {
        if (60..240).contains(&x) && (90..100).contains(&y) {
            image::Rgba([20, 20, 60, 255])
        } else {
            image::Rgba([235, 232, 225, 255])
        }
    });
    let img = DynamicImage::ImageRgba8(img);
    if format == ImageFormat::Jpeg {
        img.to_rgb8().save_with_format(path, format).unwrap();
    } else {
        img.save_with_format(path, format).unwrap();
    }
}

fn decoded(data_url: &str) -> RgbaImage {
    let b64 = data_url.strip_prefix("data:image/png;base64,").unwrap();
    image::load_from_memory_with_format(&STANDARD.decode(b64).unwrap(), ImageFormat::Png)
        .unwrap()
        .to_rgba8()
}

#[test]
fn a_photo_becomes_a_transparent_png_cut_to_the_stroke() {
    use seraphin_pdf_app_lib::signature::clean_photo;
    let dir = tempfile::tempdir().unwrap();
    for (name, format) in [("f.png", ImageFormat::Png), ("f.jpg", ImageFormat::Jpeg)] {
        let path = dir.path().join(name);
        photo(&path, format);
        let before = fs::read(&path).unwrap();

        let cleaned = clean_photo(&path, 50, "black").unwrap();

        let img = decoded(&cleaned.data_url);
        assert_eq!((img.width(), img.height()), (cleaned.width, cleaned.height));
        assert!(
            (180..=200).contains(&img.width()),
            "{name}: {}",
            img.width()
        );
        assert!(
            (10..=30).contains(&img.height()),
            "{name}: {}",
            img.height()
        );
        assert_eq!(img.get_pixel(0, 0).0[3], 0, "{name}");
        let middle = img.get_pixel(img.width() / 2, img.height() / 2).0;
        assert_eq!(middle[..3], [0, 0, 0], "{name}");
        assert!(middle[3] > 200, "{name}");
        // La foto no se toca y el resultado cabe como firma.
        assert_eq!(fs::read(&path).unwrap(), before);
        let kept = tempfile::tempdir().unwrap();
        let store = SignatureStore::new(kept.path().to_path_buf());
        let b64 = cleaned
            .data_url
            .strip_prefix("data:image/png;base64,")
            .unwrap();
        assert!(store.save(b64).is_ok());
    }
}

#[test]
fn a_photo_is_validated_and_never_echoed() {
    use seraphin_pdf_app_lib::signature::clean_photo;
    let dir = tempfile::tempdir().unwrap();
    let code = |r: SpResult<_>| {
        r.map(|_: seraphin_pdf_app_lib::signature::CleanedPhoto| ())
            .unwrap_err()
    };
    // Otra cosa con extensión de imagen, otra extensión, una ruta de red y una que no existe.
    let fake = dir.path().join("secreto.png");
    fs::write(&fake, b"esto no es una imagen").unwrap();
    let e = code(clean_photo(&fake, 50, "original"));
    assert_eq!(e.code, ErrorCode::Unsupported);
    assert!(!format!("{e:?}").contains("secreto"), "{e:?}");
    let pdf = dir.path().join("a.pdf");
    fs::write(&pdf, b"%PDF-1.4").unwrap();
    assert_eq!(
        code(clean_photo(&pdf, 50, "original")).code,
        ErrorCode::Unsupported
    );
    assert!(clean_photo(Path::new(r"\servidor\x\f.png"), 50, "original").is_err());
    assert!(clean_photo(&dir.path().join("no.png"), 50, "original").is_err());
    // Tinta desconocida.
    let ok = dir.path().join("f.png");
    photo(&ok, ImageFormat::Png);
    assert_eq!(
        code(clean_photo(&ok, 50, "verde")).code,
        ErrorCode::Unsupported
    );
    // Una foto sin firma lo dice.
    let blank = dir.path().join("blanco.png");
    DynamicImage::ImageRgba8(RgbaImage::from_pixel(
        200,
        100,
        image::Rgba([240, 240, 240, 255]),
    ))
    .save(&blank)
    .unwrap();
    let e = code(clean_photo(&blank, 50, "original"));
    assert!(format!("{e:?}").contains("No se ve ninguna firma"), "{e:?}");
}
