//! Comprimir contra el `qpdf.exe` real: qué se recomprime, qué no se toca y que la copia se ve
//! como el original (renderizando los dos con PDFium).
#![allow(clippy::unwrap_used)]

#[macro_use]
mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use common::*;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::{GrayImage, ImageEncoder, Luma, Rgb, RgbImage};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use sp_core::{CancelToken, ErrorCode, JobCtx};
use sp_docops::{DocOp, Level};

const ALREADY: &str = "Este PDF ya está bien comprimido: no se generó ninguna copia.";
const UNMEASURED: &str = "No se generó ninguna copia: no se pudo medir a qué tamaño se ven \
                          algunas imágenes, así que quedan igual, y sin tocarlas el PDF apenas \
                          se reduce.";
const TOO_LARGE: &str = "No se generó ninguna copia: algunas imágenes son demasiado grandes para \
                         recomprimirlas (más de 16 megapíxeles) y sin tocarlas el PDF apenas se \
                         reduce.";
const LARGE_KEPT: &str = "Algunas imágenes son demasiado grandes para recomprimirlas (más de 16 \
                          megapíxeles) y quedan igual.";
const STRUCTURE_ONLY: &str = "Solo se pudo optimizar la estructura; las imágenes quedan igual.";
const NORMAL: DocOp = DocOp::Compress {
    level: Level::Normal,
};
const STRONG: DocOp = DocOp::Compress {
    level: Level::Strong,
};
/// Página de prueba: 300×300 pt (4,17 pulgadas): el tope normal es de 750 px y el fuerte, de 459.
const PAGE: i64 = 300;
const FULL: &str = "260 0 0 260 20 20";
const FULL_IN_FORM: &str = "q 260 0 0 260 20 20 cm /Im0 Do Q";

// --- Imágenes ----------------------------------------------------------------------------------

/// Ruido determinista, para que nada se comprima solo.
fn noise(x: u32, y: u32) -> u8 {
    let mut n = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263);
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    ((n >> 24) % 24) as u8
}

/// Algo parecido a una foto: degradados, un disco y grano.
fn photo(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        let disc = (fx - 0.5).hypot(fy - 0.4) < 0.25;
        let r = if disc { 200.0 } else { 40.0 + 160.0 * fx };
        let g = 60.0 + 140.0 * fy;
        let b = if disc { 40.0 } else { 200.0 - 120.0 * fx };
        let n = noise(x, y);
        Rgb([r as u8 + n, g as u8 + n, b as u8 + n])
    })
}

fn gray(w: u32, h: u32) -> GrayImage {
    let colour = photo(w, h);
    GrayImage::from_fn(w, h, |x, y| Luma([colour.get_pixel(x, y).0[1]]))
}

fn jpeg_rgb(image: &RgbImage) -> Vec<u8> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 96)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    out
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
    z.write_all(data).unwrap();
    z.finish().unwrap()
}

/// Filas con el predictor PNG «Up».
fn predicted(data: &[u8], row: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut previous = vec![0u8; row];
    for line in data.chunks(row) {
        out.push(2);
        out.extend(line.iter().zip(&previous).map(|(a, b)| a.wrapping_sub(*b)));
        previous.copy_from_slice(line);
    }
    out
}

/// Diccionario de imagen con la etiqueta `tag` para encontrarla en la copia.
fn image_dict(tag: &str, w: u32, h: u32, space: impl Into<Object>, bits: i64) -> Dictionary {
    dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "SpTag" => Object::string_literal(tag),
        "Width" => i64::from(w), "Height" => i64::from(h),
        "ColorSpace" => space.into(), "BitsPerComponent" => bits,
    }
}

fn stream(mut dict: Dictionary, filter: &str, data: Vec<u8>) -> Stream {
    dict.set("Filter", filter);
    Stream::new(dict, data).with_compression(false)
}

fn rgb_jpeg(tag: &str, w: u32, h: u32) -> Stream {
    let dict = image_dict(tag, w, h, "DeviceRGB", 8);
    stream(dict, "DCTDecode", jpeg_rgb(&photo(w, h)))
}

fn rgb_flate(tag: &str, w: u32, h: u32) -> Stream {
    let dict = image_dict(tag, w, h, "DeviceRGB", 8);
    stream(dict, "FlateDecode", deflate(photo(w, h).as_raw()))
}

fn gray_flate(tag: &str, w: u32, h: u32) -> Stream {
    let dict = image_dict(tag, w, h, "DeviceGray", 8);
    stream(dict, "FlateDecode", deflate(gray(w, h).as_raw()))
}

// --- Documentos --------------------------------------------------------------------------------

struct Pdf {
    doc: Document,
    tree: ObjectId,
    pages: Vec<Object>,
    outlines: bool,
}

impl Pdf {
    fn new() -> Self {
        let mut doc = Document::with_version("1.7");
        let tree = doc.new_object_id();
        Self {
            doc,
            tree,
            pages: Vec::new(),
            outlines: false,
        }
    }

    fn add(&mut self, object: impl Into<Object>) -> ObjectId {
        self.doc.add_object(object.into())
    }

    /// Una página con `content` y esos recursos. Todas llevan además la fuente `F1`.
    fn page(&mut self, content: &str, mut resources: Dictionary) -> ObjectId {
        let font = self
            .add(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
        resources.set("Font", dictionary! { "F1" => font });
        let content = self.add(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
        let page = self.add(dictionary! {
            "Type" => "Page", "Parent" => self.tree,
            "MediaBox" => vec![0.into(), 0.into(), PAGE.into(), PAGE.into()],
            "Resources" => resources, "Contents" => content,
        });
        self.pages.push(page.into());
        page
    }

    /// Una página que dibuja la imagen con la matriz `matrix`, y un texto.
    fn image_page(&mut self, image: Stream, matrix: &str) -> ObjectId {
        let image = self.add(image);
        self.page(
            &format!("q {matrix} cm /Im0 Do Q BT /F1 14 Tf 20 8 Td (rotulo) Tj ET"),
            dictionary! { "XObject" => dictionary! { "Im0" => image } },
        )
    }

    fn save(mut self, path: &Path) -> PathBuf {
        let count = i64::try_from(self.pages.len()).unwrap();
        let first = self.pages[0].clone();
        self.doc.objects.insert(
            self.tree,
            dictionary! { "Type" => "Pages", "Count" => count, "Kids" => self.pages }.into(),
        );
        let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => self.tree };
        if self.outlines {
            let outlines = self.doc.new_object_id();
            let item = self.doc.add_object(dictionary! {
                "Title" => Object::string_literal("Capitulo"), "Parent" => outlines,
                "Dest" => vec![first, "Fit".into()],
            });
            self.doc.objects.insert(
                outlines,
                dictionary! { "Type" => "Outlines", "First" => item, "Last" => item, "Count" => 1 }
                    .into(),
            );
            catalog.set("Outlines", outlines);
        }
        let catalog = self.doc.add_object(catalog);
        self.doc.trailer.set("Root", catalog);
        self.doc.save(path).unwrap();
        path.to_path_buf()
    }
}

fn one_image(dir: &Path, image: Stream) -> PathBuf {
    let mut pdf = Pdf::new();
    pdf.image_page(image, FULL);
    pdf.save(&dir.join("a.pdf"))
}

// --- Lectura -----------------------------------------------------------------------------------

/// Una imagen de un PDF.
#[derive(Debug, Clone, PartialEq)]
struct Image {
    width: i64,
    height: i64,
    filter: String,
    raw: Vec<u8>,
    /// Los datos sin Flate (qpdf vuelve a comprimir los Flate sin cambiar lo que dicen).
    data: Vec<u8>,
    /// El diccionario sin lo que qpdf puede reescribir.
    rest: String,
}

/// Las imágenes con etiqueta.
fn images(path: &Path) -> BTreeMap<String, Image> {
    let doc = Document::load(path).unwrap();
    let mut found = BTreeMap::new();
    for object in doc.objects.values() {
        let Object::Stream(s) = object else { continue };
        let Ok(tag) = s.dict.get(b"SpTag").and_then(Object::as_str) else {
            continue;
        };
        let number = |key: &[u8]| s.dict.get(key).and_then(Object::as_i64).unwrap();
        let filter = s
            .filters()
            .map(|f| String::from_utf8_lossy(&f.join(&b'+')).into_owned())
            .unwrap_or_default();
        let data = if filter == "FlateDecode" {
            s.decompressed_content().unwrap()
        } else {
            s.content.clone()
        };
        let mut rest: Vec<String> = s
            .dict
            .iter()
            .filter(|(k, _)| {
                !matches!(
                    k.as_slice(),
                    b"Length" | b"Filter" | b"DecodeParms" | b"SMask" | b"Mask" | b"ColorSpace"
                )
            })
            .map(|(k, v)| format!("{}={v:?}", String::from_utf8_lossy(k)))
            .collect();
        rest.sort();
        let image = Image {
            width: number(b"Width"),
            height: number(b"Height"),
            filter,
            raw: s.content.clone(),
            data,
            rest: rest.join(" "),
        };
        found.insert(String::from_utf8_lossy(tag).into_owned(), image);
    }
    found
}

/// La mayor diferencia de media de un cuadro de 8×8 píxeles (y la media de todas) entre las dos
/// versiones de cada página, dibujadas a 900 px de ancho.
fn difference(a: &Path, b: &Path, password: Option<&str>) -> (f64, f64) {
    let a = pdfium().open(a, password).unwrap();
    let b = pdfium().open(b, password).unwrap();
    assert_eq!(a.page_count(), b.page_count());
    let (mut worst, mut sum, mut blocks) = (0.0_f64, 0.0, 0u64);
    for page in 0..a.page_count() {
        let x = a.render_page(page, 900).unwrap();
        let y = b.render_page(page, 900).unwrap();
        assert_eq!(x.dimensions(), y.dimensions());
        for top in (0..x.height()).step_by(8) {
            for left in (0..x.width()).step_by(8) {
                for channel in 0..3 {
                    let mean = |image: &image::RgbaImage| {
                        let (mut total, mut n) = (0u32, 0u32);
                        for j in top..(top + 8).min(image.height()) {
                            for i in left..(left + 8).min(image.width()) {
                                total += u32::from(image.get_pixel(i, j).0[channel]);
                                n += 1;
                            }
                        }
                        f64::from(total) / f64::from(n)
                    };
                    let diff = (mean(&x) - mean(&y)).abs();
                    worst = worst.max(diff);
                    sum += diff;
                    blocks += 1;
                }
            }
        }
    }
    (worst, sum / blocks as f64)
}

fn assert_looks_the_same(a: &Path, b: &Path, password: Option<&str>) {
    let (worst, mean) = difference(a, b, password);
    eprintln!("diferencia: peor cuadro {worst:.1}, media {mean:.2}");
    assert!(worst < 20.0 && mean < 3.0, "peor {worst}, media {mean}");
}

fn size(path: &Path) -> u64 {
    fs::metadata(path).unwrap().len()
}

// --- Lo que se comprime ------------------------------------------------------------------------

#[test]
fn editor_numbers_then_compresses_only_the_final_copy() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let source = one_image(tmp.path(), rgb_flate("foto", 1500, 1500));
    let original = fs::read(&source).unwrap();
    let operation: DocOp = serde_json::from_value(serde_json::json!({
        "op": "compose",
        "steps": [
            {"op":"page_numbers","position":"bottom_center","margin":"medium","format":"number","start":1},
            {"op":"compress","level":"normal"}
        ]
    })).unwrap();

    let result = exec(&q, &operation, &source, None).unwrap();
    let out = output(&result);
    assert_eq!(result.outputs.len(), 1);
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 2);
    assert_eq!(fs::read(&source).unwrap(), original);
    assert!(size(out) < size(&source));
    assert!(read(out, None).text[0].contains('1'));
}

#[test]
fn large_photo_shrinks_and_keeps_page_count() {
    let q = qpdf_or_skip!();
    for image in [
        rgb_jpeg("foto", 1500, 1500),
        rgb_flate("foto", 1500, 1500),
        gray_flate("foto", 1500, 1500),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let mut pdf = Pdf::new();
        pdf.image_page(image, FULL);
        pdf.page("BT /F1 14 Tf 20 150 Td (dos) Tj ET", Dictionary::new());
        let a = pdf.save(&tmp.path().join("informe.pdf"));

        let outcome = exec(&q, &NORMAL, &a, None).unwrap();

        let out = output(&outcome);
        assert_eq!(name(out), "informe-comprimido.pdf");
        assert!(size(out) * 3 < size(&a), "{} {}", size(&a), size(out));
        assert_eq!(read(out, None).text.len(), 2);
        let after = &images(out)["foto"];
        assert_eq!((after.width, after.height), (750, 750));
        assert_eq!(after.filter, "DCTDecode");
        assert_eq!(outcome.notices.len(), 1, "{:?}", outcome.notices);
        let notice = &outcome.notices[0];
        assert!(
            notice.starts_with("De ") && notice.contains(" MB a ") && notice.ends_with(" MB."),
            "{notice}"
        );
        assert_looks_the_same(&a, out, None);
    }
}

#[test]
fn strong_smaller_than_normal() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = one_image(tmp.path(), rgb_jpeg("foto", 1500, 1500));

    let normal = exec(&q, &NORMAL, &a, None).unwrap();
    let strong = exec(&q, &STRONG, &a, None).unwrap();

    let (normal, strong) = (output(&normal), output(&strong));
    assert!(size(strong) < size(normal));
    assert_eq!(images(strong)["foto"].width, 459);
    assert_looks_the_same(&a, strong, None);
}

#[test]
fn text_unchanged() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = one_image(tmp.path(), rgb_jpeg("foto", 1000, 1000));

    let outcome = exec(&q, &STRONG, &a, None).unwrap();

    assert_eq!(read(output(&outcome), None).text, read(&a, None).text);
    assert_eq!(read(output(&outcome), None).text, ["rotulo"]);
}

/// Con predictor PNG (lo habitual en las imágenes Flate) e `ICCBased`.
#[test]
fn predictor_and_icc_images_are_recompressed_correctly() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let mut pdf = Pdf::new();
    let pixels = photo(1200, 1200);
    let mut dict = image_dict("predictor", 1200, 1200, "DeviceRGB", 8);
    dict.set(
        "DecodeParms",
        dictionary! { "Predictor" => 15, "Colors" => 3, "Columns" => 1200 },
    );
    let data = deflate(&predicted(pixels.as_raw(), 3600));
    pdf.image_page(stream(dict, "FlateDecode", data), FULL);
    // Solo importa lo que declara el perfil: `RGB `.
    let mut header = vec![0u8; 128];
    header[16..20].copy_from_slice(b"RGB ");
    let profile = pdf.add(Stream::new(dictionary! { "N" => 3 }, header));
    let space: Vec<Object> = vec!["ICCBased".into(), profile.into()];
    let dict = image_dict("icc", 900, 900, space, 8);
    let data = deflate(photo(900, 900).as_raw());
    pdf.image_page(stream(dict, "FlateDecode", data), FULL);
    let a = pdf.save(&tmp.path().join("a.pdf"));

    let outcome = exec(&q, &NORMAL, &a, None).unwrap();

    let out = output(&outcome);
    let after = images(out);
    assert_eq!(after["predictor"].filter, "DCTDecode");
    assert_eq!(after["icc"].filter, "DCTDecode");
    assert_eq!(after["icc"].width, 750);
    assert_looks_the_same(&a, out, None);
}

// --- Lo que no se toca -------------------------------------------------------------------------

/// Además de una foto que sí se comprime, todo lo que hay que dejar como estaba.
#[test]
fn skips_cmyk_indexed_mask_decode() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let mut pdf = Pdf::new();
    pdf.image_page(rgb_jpeg("foto", 1500, 1500), FULL);
    let rgb = photo(800, 800);
    let tones = gray(800, 800);

    let cmyk: Vec<u8> = rgb
        .pixels()
        .flat_map(|p| [255 - p.0[0], 255 - p.0[1], 255 - p.0[2], 0])
        .collect();
    let dict = image_dict("cmyk", 800, 800, "DeviceCMYK", 8);
    pdf.image_page(stream(dict, "FlateDecode", deflate(&cmyk)), FULL);

    let palette: Vec<u8> = (0..=255u8).flat_map(|i| [i, 255 - i, 128]).collect();
    let space: Vec<Object> = vec![
        "Indexed".into(),
        "DeviceRGB".into(),
        255.into(),
        Object::String(palette, lopdf::StringFormat::Hexadecimal),
    ];
    let dict = image_dict("indexed", 800, 800, space, 8);
    pdf.image_page(stream(dict, "FlateDecode", deflate(tones.as_raw())), FULL);

    let mut dict = image_dict("decode", 800, 800, "DeviceGray", 8);
    dict.set("Decode", vec![Object::from(1), Object::from(0)]);
    pdf.image_page(stream(dict, "FlateDecode", deflate(tones.as_raw())), FULL);

    let mut dict = image_dict("colorkey", 800, 800, "DeviceRGB", 8);
    let key: Vec<Object> = [0, 90, 0, 90, 0, 90].map(Object::from).to_vec();
    dict.set("Mask", key);
    pdf.image_page(stream(dict, "FlateDecode", deflate(rgb.as_raw())), FULL);

    // Un bit por píxel: una imagen en gris y una máscara de recorte.
    let bits: Vec<u8> = (0..800 * 100)
        .map(|i| noise(i, 7).wrapping_mul(11))
        .collect();
    let dict = image_dict("onebit", 800, 800, "DeviceGray", 1);
    pdf.image_page(stream(dict, "FlateDecode", deflate(&bits)), FULL);
    let stencil = |tag: &str| {
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "SpTag" => Object::string_literal(tag),
            "Width" => 800, "Height" => 800, "ImageMask" => true, "BitsPerComponent" => 1,
        }
    };
    pdf.image_page(
        stream(stencil("stencil"), "FlateDecode", deflate(&bits)),
        FULL,
    );

    // Con máscara explícita: ni la imagen ni la máscara.
    let mask = pdf.add(stream(stencil("explicit"), "FlateDecode", deflate(&bits)));
    let mut dict = image_dict("masked", 800, 800, "DeviceRGB", 8);
    dict.set("Mask", mask);
    pdf.image_page(stream(dict, "FlateDecode", deflate(rgb.as_raw())), FULL);

    // Un JPEG de cuatro componentes de verdad.
    let jpeg = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/img/cmyk-adobe.jpg"),
    )
    .unwrap();
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(&jpeg))
        .with_guessed_format()
        .unwrap()
        .into_dimensions()
        .unwrap();
    let mut dict = image_dict("cmykjpeg", w, h, "DeviceCMYK", 8);
    let inverted: Vec<Object> = [1, 0, 1, 0, 1, 0, 1, 0].map(Object::from).to_vec();
    dict.set("Decode", inverted);
    pdf.image_page(stream(dict, "DCTDecode", jpeg), FULL);

    // Dos filtros encadenados.
    let mut dict = image_dict("chain", 800, 800, "DeviceRGB", 8);
    let filters: Vec<Object> = vec!["FlateDecode".into(), "DCTDecode".into()];
    dict.set("Filter", filters);
    let chained = Stream::new(dict, deflate(&jpeg_rgb(&rgb))).with_compression(false);
    pdf.image_page(chained, FULL);
    let a = pdf.save(&tmp.path().join("a.pdf"));
    let before = images(&a);

    let outcome = exec(&q, &STRONG, &a, None).unwrap();

    let out = output(&outcome);
    let after = images(out);
    assert_eq!(after["foto"].width, 459);
    assert_eq!(after.len(), before.len());
    for (tag, image) in &before {
        if tag == "foto" {
            continue;
        }
        let kept = &after[tag];
        assert_eq!(kept.rest, image.rest, "{tag}");
        assert_eq!(
            (kept.width, kept.height),
            (image.width, image.height),
            "{tag}"
        );
        // qpdf vuelve a comprimir los Flate: lo que dicen tiene que ser idéntico.
        assert!(kept.data == image.data, "{tag} cambió");
        if image.filter == "DCTDecode" {
            assert!(kept.raw == image.raw, "{tag} cambió");
        }
    }
    assert_looks_the_same(&a, out, None);
}

#[test]
fn smask_keeps_dimensions() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let mut pdf = Pdf::new();
    let alpha: Vec<u8> = (0..1200u32 * 1200)
        .map(|i| (i % 1200 * 255 / 1200) as u8)
        .collect();
    let mask = pdf.add(stream(
        image_dict("alpha", 1200, 1200, "DeviceGray", 8),
        "FlateDecode",
        deflate(&alpha),
    ));
    let mut image = rgb_flate("foto", 1200, 1200);
    image.dict.set("SMask", mask);
    let image = pdf.add(image);
    // Algo debajo, para que la transparencia se note.
    pdf.page(
        "0 0.5 0 rg 0 0 300 150 re f q 260 0 0 260 20 20 cm /Im0 Do Q",
        dictionary! { "XObject" => dictionary! { "Im0" => image } },
    );
    // Con `Matte` la imagen va premultiplicada: no se toca.
    let mut soft = gray_flate("matte-alpha", 800, 800);
    let black: Vec<Object> = [0, 0, 0].map(Object::from).to_vec();
    soft.dict.set("Matte", black);
    let soft = pdf.add(soft);
    let mut matted = rgb_flate("matte", 800, 800);
    matted.dict.set("SMask", soft);
    pdf.image_page(matted, FULL);
    let a = pdf.save(&tmp.path().join("a.pdf"));
    let before = images(&a);

    let outcome = exec(&q, &STRONG, &a, None).unwrap();

    let out = output(&outcome);
    let after = images(out);
    assert_eq!((after["foto"].width, after["foto"].height), (1200, 1200));
    assert_eq!(after["foto"].filter, "DCTDecode");
    for tag in ["alpha", "matte", "matte-alpha"] {
        assert!(after[tag].data == before[tag].data, "{tag} cambió");
    }
    assert_looks_the_same(&a, out, None);
}

// --- Cuántos píxeles se dejan ------------------------------------------------------------------

/// Una imagen dibujada mucho más grande que la página (recortada) conserva su resolución.
#[test]
fn oversized_placements_are_not_degraded() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let mut pdf = Pdf::new();
    // Diez veces la página, recortada por ella: se ve una parte.
    pdf.image_page(rgb_jpeg("recorte", 2000, 2000), "3000 0 0 3000 -1500 -1500");
    // Dos veces la página: el tope se calcula sobre lo dibujado (600 pt a 180 ppp = 1500 px).
    pdf.image_page(rgb_jpeg("doble", 2000, 2000), "600 0 0 600 -150 -150");
    // A tamaño de sello: manda el tope de la página, no lo dibujado.
    pdf.image_page(rgb_jpeg("sello", 2000, 2000), "30 0 0 30 100 100");
    // Girada 90 grados y estirada: ningún eje baja de la resolución pedida.
    pdf.image_page(rgb_jpeg("tira", 3000, 300), "0 290 -290 0 295 5");
    let a = pdf.save(&tmp.path().join("a.pdf"));

    let outcome = exec(&q, &NORMAL, &a, None).unwrap();

    let out = output(&outcome);
    let after = images(out);
    assert_eq!(after["recorte"].width, 2000);
    assert_eq!(after["doble"].width, 1500);
    assert_eq!(after["sello"].width, 750);
    assert_eq!((after["tira"].width, after["tira"].height), (3000, 300));
    assert_looks_the_same(&a, out, None);
}

/// Formularios con su matriz, patrones, imágenes compartidas, dentro de anotaciones y junto a
/// imágenes en línea.
#[test]
fn every_way_of_drawing_an_image_counts() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let mut pdf = Pdf::new();
    let form = |pdf: &mut Pdf, image: ObjectId, scale: i64, content: &str| {
        let matrix: Vec<Object> = [scale, 0, 0, scale, 0, 0].map(Object::from).to_vec();
        pdf.add(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form",
                "BBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
                "Matrix" => matrix,
                "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image } },
            },
            content.as_bytes().to_vec(),
        ))
    };

    // Compartida: pequeña en una página y a doble tamaño (por la matriz del formulario) en otra.
    let shared = pdf.add(rgb_jpeg("compartida", 2000, 2000));
    pdf.page(
        "q 30 0 0 30 10 10 cm /Im0 Do Q",
        dictionary! { "XObject" => dictionary! { "Im0" => shared } },
    );
    let double = form(&mut pdf, shared, 2, "q 300 0 0 300 -75 -75 cm /Im0 Do Q");
    pdf.page(
        "/Fm0 Do",
        dictionary! { "XObject" => dictionary! { "Fm0" => double } },
    );

    // Solo en un formulario.
    let inside = pdf.add(rgb_jpeg("formulario", 2000, 2000));
    let whole = form(&mut pdf, inside, 1, FULL_IN_FORM);
    pdf.page(
        "q /Fm0 Do Q",
        dictionary! { "XObject" => dictionary! { "Fm0" => whole } },
    );

    // En un patrón de mosaico cuya matriz la amplía a cuatro veces la página.
    let tiled = pdf.add(rgb_jpeg("patron", 2000, 2000));
    let matrix: Vec<Object> = [4, 0, 0, 4, 0, 0].map(Object::from).to_vec();
    let pattern = pdf.add(Stream::new(
        dictionary! {
            "Type" => "Pattern", "PatternType" => 1, "PaintType" => 1, "TilingType" => 1,
            "BBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
            "XStep" => 300, "YStep" => 300, "Matrix" => matrix,
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => tiled } },
        },
        b"q 300 0 0 300 0 0 cm /Im0 Do Q".to_vec(),
    ));
    pdf.page(
        "/Pattern cs /P0 scn 0 0 300 300 re f",
        dictionary! { "Pattern" => dictionary! { "P0" => pattern } },
    );

    // Dibujada por la página y por una anotación: no se puede saber a qué tamaño sale.
    let stamped = pdf.add(rgb_jpeg("anotacion", 2000, 2000));
    let appearance = form(&mut pdf, stamped, 1, FULL_IN_FORM);
    let page = pdf.page(
        "q 30 0 0 30 10 10 cm /Im0 Do Q",
        dictionary! { "XObject" => dictionary! { "Im0" => stamped } },
    );
    let stamp = pdf.add(dictionary! {
        "Type" => "Annot", "Subtype" => "Stamp", "F" => 4,
        "Rect" => vec![0.into(), 0.into(), 300.into(), 300.into()],
        "AP" => dictionary! { "N" => appearance },
    });
    pdf.doc
        .get_dictionary_mut(page)
        .unwrap()
        .set("Annots", vec![Object::from(stamp)]);

    // En la misma página que una imagen en línea: no se arriesga a medir mal.
    let beside = pdf.add(rgb_jpeg("en-linea", 2000, 2000));
    pdf.page(
        "q 30 0 0 30 200 200 cm BI /W 2 /H 2 /CS /G /BPC 8 ID @P`p EI Q \
         q 260 0 0 260 20 20 cm /Im0 Do Q",
        dictionary! { "XObject" => dictionary! { "Im0" => beside } },
    );
    let a = pdf.save(&tmp.path().join("a.pdf"));
    let before = images(&a);

    let outcome = exec(&q, &NORMAL, &a, None).unwrap();

    let out = output(&outcome);
    let after = images(out);
    // 600 pt dibujados a 180 ppp.
    assert_eq!(after["compartida"].width, 1500);
    assert_eq!(after["formulario"].width, 750);
    assert_eq!(after["patron"].width, 2000);
    // Lo que no se puede medir no se toca.
    for tag in ["anotacion", "en-linea"] {
        assert!(after[tag].raw == before[tag].raw, "{tag} cambió");
    }
    assert_looks_the_same(&a, out, None);
}

/// Ampliada en la página (pocos puntos por pulgada), los defectos de JPEG se verían enormes.
#[test]
fn low_resolution_images_are_left_alone() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let mut pdf = Pdf::new();
    pdf.image_page(rgb_jpeg("foto", 1500, 1500), FULL);
    // 160 px en 3,6 pulgadas: 44 ppp. Cuadros de colores, como un logotipo pequeño.
    let squares = RgbImage::from_fn(160, 160, |x, y| {
        let on = (x / 10 + y / 10) % 2 == 0;
        let n = noise(x, y);
        Rgb([
            if on { 220 } else { 20 } + n,
            (x as u8).wrapping_add(n),
            y as u8,
        ])
    });
    let dict = image_dict("pequena", 160, 160, "DeviceRGB", 8);
    pdf.image_page(stream(dict, "FlateDecode", deflate(squares.as_raw())), FULL);
    let a = pdf.save(&tmp.path().join("a.pdf"));
    let before = images(&a);

    let outcome = exec(&q, &NORMAL, &a, None).unwrap();

    let after = images(output(&outcome));
    assert_eq!(after["foto"].width, 750);
    assert_eq!(after["pequena"].filter, "FlateDecode");
    assert!(after["pequena"].data == before["pequena"].data);
}

// --- Lo que no se puede medir: fallar en cerrado -----------------------------------------------

const SMALL: &str = "q 30 0 0 30 10 10 cm /Im0 Do Q";
const HUGE: &str = "q 300 0 0 300 0 0 cm /Im0 Do Q";

/// Un formulario de la página entera.
fn wrapper(resources: Dictionary, content: &str) -> Stream {
    let dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Form",
        "BBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
        "Resources" => resources,
    };
    Stream::new(dict, content.as_bytes().to_vec())
}

/// La única imagen se dibuja pequeña y, de una forma que no se sabe seguir, a toda la página: no
/// se puede tocar y sin ella no hay nada que ganar.
fn assert_left_alone(q: &sp_organize::Qpdf, label: &str, pdf: Pdf) {
    let tmp = tempfile::tempdir().unwrap();
    let a = pdf.save(&tmp.path().join("a.pdf"));

    let error = exec(q, &NORMAL, &a, None)
        .map(|o| images(output(&o))["foto"].width)
        .expect_err(label);

    assert_eq!(error.code, ErrorCode::Unsupported, "{label}");
    assert_eq!(error.detail.as_deref(), Some(UNMEASURED), "{label}");
    assert!(error.user_detail);
}

/// `PDFium` busca en los recursos de la página lo que no está en los del formulario.
#[test]
fn names_resolved_through_the_page_are_not_guessed() {
    let q = qpdf_or_skip!();
    // Un formulario con `/Resources` vacío que dibuja una imagen de la página.
    let mut pdf = Pdf::new();
    let image = pdf.add(rgb_jpeg("foto", 2000, 2000));
    let form = pdf.add(wrapper(Dictionary::new(), HUGE));
    pdf.page(
        &format!("{SMALL} /Fm0 Do"),
        dictionary! { "XObject" => dictionary! { "Im0" => image, "Fm0" => form } },
    );
    assert_left_alone(&q, "nombre de la página", pdf);

    // Y un patrón de la página pintado desde un formulario que lo agranda.
    let mut pdf = Pdf::new();
    let image = pdf.add(rgb_jpeg("foto", 2000, 2000));
    let pattern = pdf.add(Stream::new(
        dictionary! {
            "Type" => "Pattern", "PatternType" => 1, "PaintType" => 1, "TilingType" => 1,
            "BBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
            "XStep" => 300, "YStep" => 300,
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image } },
        },
        SMALL.as_bytes().to_vec(),
    ));
    let mut form = wrapper(Dictionary::new(), "/Pattern cs /P0 scn 0 0 300 300 re f");
    let four: Vec<Object> = [4, 0, 0, 4, 0, 0].map(Object::from).to_vec();
    form.dict.set("Matrix", four);
    let form = pdf.add(form);
    pdf.page(
        "/Fm0 Do",
        dictionary! {
            "XObject" => dictionary! { "Fm0" => form },
            "Pattern" => dictionary! { "P0" => pattern },
        },
    );
    assert_left_alone(&q, "patrón de la página", pdf);
}

/// lopdf no sigue un `/Filter` indirecto (daría los bytes comprimidos) ni avisa de un Flate
/// cortado (daría solo el principio).
#[test]
fn content_that_cannot_be_decoded_for_sure_is_unreadable() {
    let q = qpdf_or_skip!();
    for label in ["filtro indirecto", "parámetros indirectos", "cortado"] {
        let mut pdf = Pdf::new();
        let image = pdf.add(rgb_jpeg("foto", 2000, 2000));
        let page = pdf.page(
            SMALL,
            dictionary! { "XObject" => dictionary! { "Im0" => image } },
        );
        let filler = "0 0 m 1 1 l S\n".repeat(400);
        let mut data = deflate(format!("{filler}{HUGE}").as_bytes());
        let mut dict = dictionary! { "Filter" => "FlateDecode" };
        match label {
            "filtro indirecto" => {
                let filter = pdf.add(Object::Name(b"FlateDecode".to_vec()));
                dict.set("Filter", filter);
            }
            "parámetros indirectos" => {
                let one = pdf.add(Object::Integer(1));
                dict.set("DecodeParms", dictionary! { "Predictor" => one });
            }
            _ => data.truncate(data.len() / 2),
        }
        let hidden = pdf.add(Stream::new(dict, data).with_compression(false));
        let dict = pdf.doc.get_dictionary_mut(page).unwrap();
        let first = dict.get(b"Contents").unwrap().clone();
        dict.set("Contents", vec![first, hidden.into()]);
        assert_left_alone(&q, label, pdf);
    }
}

#[test]
fn targets_of_unknown_kind_are_not_ignored() {
    let q = qpdf_or_skip!();
    for label in ["Subtype indirecto", "sin Subtype"] {
        let mut pdf = Pdf::new();
        let image = pdf.add(rgb_jpeg("foto", 2000, 2000));
        let resources = dictionary! { "XObject" => dictionary! { "Im0" => image } };
        let mut form = wrapper(resources, HUGE);
        if label == "sin Subtype" {
            form.dict.remove(b"Subtype");
        } else {
            let kind = pdf.add(Object::Name(b"Form".to_vec()));
            form.dict.set("Subtype", kind);
        }
        let form = pdf.add(form);
        pdf.page(
            &format!("{SMALL} /Fm0 Do"),
            dictionary! { "XObject" => dictionary! { "Im0" => image, "Fm0" => form } },
        );
        assert_left_alone(&q, label, pdf);
    }
}

/// Unas decenas de KiB que descomprimidos son millones de operadores: se deja de medir sin
/// guardarlos todos. 31 MiB pasan del tope de un flujo; 15 MiB caben, pero no sus operadores, y
/// veinte de 15 MiB pasan del de todo el documento.
#[test]
fn hostile_content_is_given_up_on() {
    let q = qpdf_or_skip!();
    let bombs = [
        ("31 MiB", 480, "q ", 1),
        ("ocho millones de q", 240, "q ", 1),
        ("veinte formularios", 240, "  ", 20),
    ];
    for (label, chunks, token, forms) in bombs {
        let mut z = ZlibEncoder::new(Vec::new(), Compression::best());
        let chunk = token.repeat(1 << 15);
        for _ in 0..chunks {
            z.write_all(chunk.as_bytes()).unwrap();
        }
        let data = z.finish().unwrap();
        let mut pdf = Pdf::new();
        let image = pdf.add(rgb_jpeg("foto", 2000, 2000));
        let mut xobjects = dictionary! { "Im0" => image };
        let mut content = SMALL.to_owned();
        for n in 0..forms {
            let mut bomb = wrapper(Dictionary::new(), "");
            bomb.dict.set("Filter", "FlateDecode");
            bomb.set_content(data.clone());
            let bomb = pdf.add(bomb.with_compression(false));
            xobjects.set(format!("Fm{n}"), bomb);
            content.push_str(&format!(" /Fm{n} Do"));
        }
        pdf.page(&content, dictionary! { "XObject" => xobjects });
        assert_left_alone(&q, label, pdf);
    }
}

/// Si además la estructura gana, se entrega sin dibujarla (`PDFium` gastaría gigas) y se avisa.
#[test]
fn hostile_content_is_never_rendered() {
    let q = qpdf_or_skip!();
    for broken_table in [false, true] {
        never_rendered(&q, broken_table);
    }
}

fn never_rendered(q: &sp_organize::Qpdf, broken_table: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
    let chunk = "q ".repeat(1 << 15);
    for _ in 0..480 {
        z.write_all(chunk.as_bytes()).unwrap();
    }
    let mut pdf = Pdf::new();
    let mut bomb = wrapper(Dictionary::new(), "");
    bomb.dict.set("Filter", "FlateDecode");
    bomb.set_content(z.finish().unwrap());
    let bomb = pdf.add(bomb.with_compression(false));
    pdf.page(
        &format!("/Fm0 Do {}", "0 0 m 10 10 l S\n".repeat(60_000)),
        dictionary! { "XObject" => dictionary! { "Fm0" => bomb } },
    );
    let a = pdf.save(&tmp.path().join("a.pdf"));
    if broken_table {
        break_xref(&a);
    }

    let outcome = exec(q, &NORMAL, &a, None).unwrap();

    assert!(size(output(&outcome)) * 2 < size(&a));
    assert_eq!(outcome.notices[0], STRUCTURE_ONLY, "{:?}", outcome.notices);
}

/// Deja `startxref` apuntando a cualquier sitio: lopdf rehace la tabla y entonces no se fía.
fn break_xref(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    let at = bytes.windows(9).rposition(|w| w == b"startxref").unwrap();
    bytes.truncate(at);
    bytes.extend_from_slice(b"startxref\n7\n%%EOF\n");
    fs::write(path, bytes).unwrap();
}

/// Más de 16 megapíxeles: se queda como está y se dice por qué.
#[test]
fn too_large_images_are_reported() {
    let q = qpdf_or_skip!();
    let huge = || {
        let data: Vec<u8> = (0..4100u32 * 4100)
            .map(|i| ((i % 4100) / 17 + (i / 4100) / 13) as u8)
            .collect();
        let mut z = ZlibEncoder::new(Vec::new(), Compression::best());
        z.write_all(&data).unwrap();
        let dict = image_dict("enorme", 4100, 4100, "DeviceGray", 8);
        stream(dict, "FlateDecode", z.finish().unwrap())
    };
    let tmp = tempfile::tempdir().unwrap();
    let alone = one_image(tmp.path(), huge());

    let error = exec(&q, &NORMAL, &alone, None).unwrap_err();

    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(error.detail.as_deref(), Some(TOO_LARGE));
    assert!(error.user_detail);

    let mut pdf = Pdf::new();
    pdf.image_page(huge(), FULL);
    pdf.image_page(rgb_jpeg("foto", 1500, 1500), FULL);
    let both = pdf.save(&tmp.path().join("dos.pdf"));
    let before = images(&both);

    let outcome = exec(&q, &NORMAL, &both, None).unwrap();

    let after = images(output(&outcome));
    assert!(after["enorme"].data == before["enorme"].data);
    assert_eq!(after["foto"].width, 750);
    assert_eq!(outcome.notices[0], LARGE_KEPT, "{:?}", outcome.notices);
    assert_eq!(outcome.notices.len(), 2);
}

/// Ganar menos de un 3 % no merece otra copia.
#[test]
fn a_tiny_gain_is_not_delivered() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    // Una imagen que no se toca (ampliada) y casi nada más.
    let mut pdf = Pdf::new();
    let data: Vec<u8> = (0..300u32 * 300 * 3)
        .map(|i| noise(i, i / 900).wrapping_mul(11))
        .collect();
    let dict = image_dict("foto", 300, 300, "DeviceRGB", 8);
    pdf.image_page(
        stream(dict, "FlateDecode", deflate(&data)),
        "3000 0 0 3000 0 0",
    );
    let plain = pdf.save(&tmp.path().join("plano.pdf"));
    let tight = tmp.path().join("a.pdf");
    let args = [
        "--recompress-flate",
        "--compression-level=9",
        "--object-streams=disable",
        plain.to_str().unwrap(),
        tight.to_str().unwrap(),
    ]
    .map(str::to_owned);
    q.run(&args, &ctx()).unwrap();

    let error = exec(&q, &NORMAL, &tight, None).unwrap_err();

    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(error.detail.as_deref(), Some(ALREADY));
}

// --- Protección, avisos y errores --------------------------------------------------------------

#[test]
fn already_small_gives_error_and_no_file() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let plain = write(&tmp.path().join("plano.pdf"), &spec(2));
    let optimized = tmp.path().join("a.pdf");
    let args = [
        "--object-streams=generate",
        "--recompress-flate",
        "--compression-level=9",
        plain.to_str().unwrap(),
        optimized.to_str().unwrap(),
    ]
    .map(str::to_owned);
    q.run(&args, &ctx()).unwrap();

    for level in [&NORMAL, &STRONG] {
        let error = exec(&q, level, &optimized, None).unwrap_err();

        assert_eq!(error.code, ErrorCode::Unsupported);
        assert_eq!(error.detail.as_deref(), Some(ALREADY));
        assert!(error.user_detail);
    }
}

#[test]
fn keeps_encryption_and_bookmarks() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let mut pdf = Pdf::new();
    pdf.image_page(rgb_jpeg("foto", 1500, 1500), FULL);
    pdf.outlines = true;
    let plain = pdf.save(&tmp.path().join("plano.pdf"));
    let both = encrypt(&q, &plain, "a.pdf", "usuario", "dueno", &["--print=none"]);
    let restricted = encrypt(&q, &plain, "r.pdf", "", "dueno", &["--extract=n"]);

    for given in [None, Some("mal")] {
        let error = exec(&q, &NORMAL, &both, given).unwrap_err();
        assert_eq!(error.code, ErrorCode::Password);
    }
    let protection = |path: &Path| {
        let args = [
            "--password=dueno",
            "--json=2",
            "--json-key=encrypt",
            path.to_str().unwrap(),
        ]
        .map(str::to_owned);
        q.run(&args, &ctx())
            .unwrap()
            .stdout
            .lines()
            // Cambian con cada archivo; el cifrado y los permisos, no.
            .filter(|line| !line.contains("matched") && !line.contains("password"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    for (input, password) in [
        (&both, Some("usuario")),
        (&both, Some("dueno")),
        (&restricted, None),
    ] {
        let outcome = exec(&q, &NORMAL, input, password).unwrap();

        let out = output(&outcome);
        for given in [None, Some("usuario"), Some("dueno")] {
            assert_eq!(
                try_read(out, given).is_some(),
                try_read(input, given).is_some(),
                "{given:?}"
            );
        }
        assert!(read(out, Some("dueno")).encrypted);
        assert_eq!(protection(out), protection(input));
        assert!(size(out) * 3 < size(input));
        let doc = Document::load_with_password(out, "dueno").unwrap();
        assert!(doc.catalog().unwrap().has(b"Outlines"));
        assert_looks_the_same(input, out, Some("dueno"));
        fs::remove_file(out).unwrap();
    }
}

#[test]
fn signed_input_warns() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            signed: true,
            ..spec(40)
        },
    );

    let outcome = exec(&q, &NORMAL, &a, None).unwrap();

    assert!(
        outcome.notices[0].contains("firma digital"),
        "{:?}",
        outcome.notices
    );
}

/// Un archivo que lopdf no puede reescribir con fidelidad (tabla de referencias rota).
#[test]
fn unfaithful_load_only_optimizes_the_structure() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let mut pdf = Pdf::new();
    pdf.image_page(rgb_jpeg("foto", 1500, 1500), FULL);
    // Relleno que la sola estructura ya comprime.
    pdf.page(&"0 0 m 10 10 l S\n".repeat(20_000), Dictionary::new());
    let a = pdf.save(&tmp.path().join("a.pdf"));
    break_xref(&a);

    let outcome = exec(&q, &NORMAL, &a, None).unwrap();

    let out = output(&outcome);
    assert!(
        outcome.notices.iter().any(|n| n == STRUCTURE_ONLY),
        "{:?}",
        outcome.notices
    );
    assert_eq!(images(out)["foto"].width, 1500);
    assert_looks_the_same(&a, out, None);
}

#[test]
fn damaged_input() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a.pdf");
    fs::write(&a, "esto no es un PDF").unwrap();

    let error = exec(&q, &NORMAL, &a, None).unwrap_err();

    assert_eq!(error.code, ErrorCode::CorruptPdf);
}

#[test]
fn cancel_leaves_no_output() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let mut pdf = Pdf::new();
    for tag in ["a", "b", "c"] {
        pdf.image_page(rgb_jpeg(tag, 900, 900), FULL);
    }
    let a = pdf.save(&tmp.path().join("a.pdf"));

    let cancel = CancelToken::new();
    cancel.cancel();
    let error = exec_with(&q, &NORMAL, &a, None, &JobCtx::for_test(cancel)).unwrap_err();

    assert_eq!(error.code, ErrorCode::Cancelled);
}
