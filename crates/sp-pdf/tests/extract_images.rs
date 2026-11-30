#![allow(clippy::unwrap_used)]

use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use sp_pdf::{ImageFormat, test_service};

fn image_stream() -> Stream {
    let dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => 2, "Height" => 2,
        "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
    };
    Stream::new(dict, vec![200u8; 12])
}

#[test]
fn only_images_referenced_by_page_resources_are_extracted() {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let used = doc.add_object(image_stream());
    let _orphan = doc.add_object(image_stream());
    let content = doc.add_object(Stream::new(Dictionary::new(), Vec::new()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
        "Contents" => content,
        "Resources" => dictionary! { "XObject" => dictionary! { "Im1" => used } },
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(
            dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
        ),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);

    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("t.pdf");
    doc.save(&pdf).unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();

    let svc = test_service();
    let d = svc.open(&pdf, None).unwrap();
    let files = d.extract_images(&out, ImageFormat::Png).unwrap();
    assert_eq!(files.len(), 1, "la imagen huérfana no debe extraerse");
}

/// PDF de una página con un único JPEG incrustado (DCTDecode).
fn pdf_with_jpeg(path: &std::path::Path) {
    let mut jpeg = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 4, image::Rgb([10, 20, 30])))
        .write_to(
            &mut std::io::Cursor::new(&mut jpeg),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let img = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 4, "Height" => 4,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8, "Filter" => "DCTDecode",
        },
        jpeg,
    ));
    let content = doc.add_object(Stream::new(Dictionary::new(), Vec::new()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
        "Contents" => content,
        "Resources" => dictionary! { "XObject" => dictionary! { "Im1" => img } },
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(
            dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
        ),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.save(path).unwrap();
}

#[test]
fn jpeg_passthrough_never_overwrites_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("j.pdf");
    pdf_with_jpeg(&pdf);
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(out.join("imagen-1.jpg"), b"ajeno").unwrap();

    let svc = test_service();
    let d = svc.open(&pdf, None).unwrap();
    assert!(d.extract_images(&out, ImageFormat::Jpg).is_err());
    assert_eq!(std::fs::read(out.join("imagen-1.jpg")).unwrap(), b"ajeno");
}
