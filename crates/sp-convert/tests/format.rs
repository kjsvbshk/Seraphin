#![allow(clippy::unwrap_used)]

use sp_convert::Format;
use std::path::Path;

#[test]
fn detects_by_extension_case_insensitive() {
    assert_eq!(Format::from_path(Path::new("FOTO.JPEG")), Some(Format::Jpg));
    assert_eq!(Format::from_path(Path::new("a.jfif")), Some(Format::Jpg));
    assert_eq!(Format::from_path(Path::new("x.htm")), Some(Format::Html));
    assert_eq!(Format::from_path(Path::new("x.tif")), Some(Format::Tiff));
    assert_eq!(Format::from_path(Path::new("x.DOCX")), Some(Format::Docx));
    assert_eq!(Format::from_path(Path::new("x.exe")), None);
    assert_eq!(Format::from_path(Path::new("sin_extension")), None);
}

#[test]
fn extension_roundtrips() {
    for f in [
        Format::Pdf,
        Format::Docx,
        Format::Tiff,
        Format::Jpg,
        Format::Zip,
    ] {
        assert_eq!(
            Format::from_path(Path::new(&format!("a.{}", f.extension()))),
            Some(f)
        );
    }
}
