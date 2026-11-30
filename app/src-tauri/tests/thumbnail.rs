#![allow(clippy::unwrap_used)]

use seraphin_pdf_app_lib::thumbnail::thumbnail_data_url;
use sp_core::ErrorCode;
use std::fs;

#[test]
fn valid_image_gives_png_data_url_within_max_px() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("foto.jpg");
    image::RgbImage::new(400, 200).save(&path).unwrap();
    let url = thumbnail_data_url(&path, 64).unwrap();
    assert!(url.starts_with("data:image/png;base64,"), "{url}");
}

#[test]
fn max_px_is_clamped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    image::RgbImage::new(2000, 1000).save(&path).unwrap();
    // 0 se eleva a 32 y 99999 se reduce a 512: ambos funcionan.
    assert!(thumbnail_data_url(&path, 0).is_ok());
    assert!(thumbnail_data_url(&path, 99_999).is_ok());
}

#[test]
fn disallowed_extension_is_unsupported() {
    let dir = tempfile::tempdir().unwrap();
    let txt = dir.path().join("nota.txt");
    fs::write(&txt, b"hola").unwrap();
    assert_eq!(
        thumbnail_data_url(&txt, 64).unwrap_err().code,
        ErrorCode::Unsupported
    );
    // Los PDF tampoco son imágenes.
    let pdf = dir.path().join("a.pdf");
    fs::write(&pdf, b"%PDF-1.4").unwrap();
    assert_eq!(
        thumbnail_data_url(&pdf, 64).unwrap_err().code,
        ErrorCode::Unsupported
    );
}

#[test]
fn heic_is_unsupported_for_previews() {
    let dir = tempfile::tempdir().unwrap();
    let heic = dir.path().join("a.heic");
    fs::write(&heic, b"x").unwrap();
    assert_eq!(
        thumbnail_data_url(&heic, 64).unwrap_err().code,
        ErrorCode::Unsupported
    );
}

#[test]
fn corrupt_image_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("rota.png");
    fs::write(&bad, b"no soy un png").unwrap();
    assert!(thumbnail_data_url(&bad, 64).is_err());
}

#[test]
fn exif_orientation_is_applied() {
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("girada.jpg");
    image::RgbImage::new(120, 60).save(&path).unwrap();
    // APP1 «Exif» con la orientación 6 (girar 90°) justo tras el SOI.
    let mut exif = vec![b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 42, 0, 8, 0, 0, 0];
    exif.extend_from_slice(&[1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]);
    let mut jpeg = fs::read(&path).unwrap();
    let mut segment = vec![0xFF, 0xE1];
    segment.extend(u16::try_from(exif.len() + 2).unwrap().to_be_bytes());
    segment.extend(exif);
    jpeg.splice(2..2, segment);
    fs::write(&path, jpeg).unwrap();
    let url = thumbnail_data_url(&path, 120).unwrap();
    let png = base64::engine::general_purpose::STANDARD
        .decode(url.trim_start_matches("data:image/png;base64,"))
        .unwrap();
    let thumb = image::load_from_memory(&png).unwrap();
    assert!(thumb.height() > thumb.width());
}
