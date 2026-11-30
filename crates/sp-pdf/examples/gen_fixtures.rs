//! Genera, de forma determinista, las imágenes de `tests/fixtures/img/`.
//!
//! Uso: `cargo run -p sp-pdf --example gen_fixtures -- tests/fixtures/img`
//!
//! Con `--escaneado <imagen> <salida.pdf>` solo crea el PDF «escaneado» (una página con la imagen
//! y sin texto) con el propio `images_to_pdf` de sp-pdf; necesita `vendor/pdfium/bin`:
//! `cargo run -p sp-pdf --example gen_fixtures -- --escaneado tests/fixtures/img/horizontal.png tests/fixtures/escaneado.pdf`
#![allow(clippy::unwrap_used, clippy::expect_used)]

use image::codecs::gif::{GifEncoder, Repeat};
use image::codecs::jpeg::JpegEncoder;
use image::{Delay, DynamicImage, Frame, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use std::fs::{self, File};
use std::io::{BufWriter, Cursor};
use std::path::Path;
use tiff::encoder::{TiffEncoder, colortype};

fn gradient(w: u32, h: u32, seed: u8) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        let r = (x * 255 / w.max(1)) as u8;
        let g = (y * 255 / h.max(1)) as u8;
        let b = seed.wrapping_add(((x / 10 + y / 10) % 2) as u8 * 80);
        Rgb([r, g, b])
    })
}

/// PDF de una página con la imagen `img` y sin texto (simula un escaneo). No sobrescribe.
fn escaneado(img: &Path, out: &Path) {
    let svc = sp_pdf::test_service();
    svc.images_to_pdf(
        &[img.to_path_buf()],
        &sp_pdf::ImageToPdfOptions::default(),
        out,
    )
    .unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--escaneado") {
        let (img, out) = (args.get(1).expect("imagen"), args.get(2).expect("salida"));
        escaneado(Path::new(img), Path::new(out));
        return;
    }
    let dir = args.first().expect("directorio de salida");
    let dir = Path::new(&dir);
    fs::create_dir_all(dir).unwrap();

    // vertical.jpg: almacenada apaisada 200x120 con EXIF Orientation = 6 (se muestra 120x200).
    let mut jpg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpg, 80)
        .encode_image(&DynamicImage::ImageRgb8(gradient(200, 120, 10)))
        .unwrap();
    // APP1 Exif mínimo (big endian, 1 entrada: Orientation SHORT = 6) justo tras SOI.
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"MM\x00\x2a\x00\x00\x00\x08");
    tiff.extend_from_slice(&[0x00, 0x01]); // 1 entrada
    tiff.extend_from_slice(&[0x01, 0x12, 0x00, 0x03, 0, 0, 0, 1, 0x00, 0x06, 0, 0]);
    tiff.extend_from_slice(&[0, 0, 0, 0]); // sin siguiente IFD
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend_from_slice(&tiff);
    let len = u16::try_from(app1.len() + 2).unwrap();
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&app1);
    out.extend_from_slice(&jpg[2..]);
    fs::write(dir.join("vertical.jpg"), out).unwrap();

    // horizontal.png: 160x100.
    gradient(160, 100, 120)
        .save_with_format(dir.join("horizontal.png"), ImageFormat::Png)
        .unwrap();

    // plano.bmp: 90x90.
    gradient(90, 90, 200)
        .save_with_format(dir.join("plano.bmp"), ImageFormat::Bmp)
        .unwrap();

    // foto.webp: 128x96 (lossless).
    gradient(128, 96, 60)
        .save_with_format(dir.join("foto.webp"), ImageFormat::WebP)
        .unwrap();

    // anim.gif: 2 fotogramas 64x48; el primero es rojizo, el segundo azulado.
    let mut gif = GifEncoder::new(BufWriter::new(File::create(dir.join("anim.gif")).unwrap()));
    gif.set_repeat(Repeat::Infinite).unwrap();
    for color in [[220, 40, 40, 255], [40, 40, 220, 255]] {
        let img = RgbaImage::from_pixel(64, 48, Rgba(color));
        gif.encode_frame(Frame::from_parts(
            img,
            0,
            0,
            Delay::from_numer_denom_ms(100, 1),
        ))
        .unwrap();
    }
    drop(gif);

    // multi.tif: 2 fotogramas RGB8 (100x60 y 60x100).
    let mut buf = Cursor::new(Vec::new());
    {
        let mut enc = TiffEncoder::new(&mut buf).unwrap();
        for (w, h, seed) in [(100u32, 60u32, 30u8), (60, 100, 140)] {
            let img = gradient(w, h, seed);
            enc.write_image::<colortype::RGB8>(w, h, img.as_raw())
                .unwrap();
        }
    }
    fs::write(dir.join("multi.tif"), buf.into_inner()).unwrap();
}
