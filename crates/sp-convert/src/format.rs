use serde::{Deserialize, Serialize};
use std::path::Path;
use strum::EnumIter;

/// Formato de archivo conocido por la capa de conversión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, EnumIter)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Pdf,
    Doc,
    Docx,
    Odt,
    Rtf,
    Txt,
    Hwp,
    Epub,
    Pages,
    Xls,
    Xlsx,
    Ods,
    Csv,
    Tsv,
    Ppt,
    Pptx,
    Odp,
    #[serde(alias = "htm")]
    Html,
    #[serde(alias = "jpeg", alias = "jfif")]
    Jpg,
    Png,
    Gif,
    Bmp,
    #[serde(alias = "tif")]
    Tiff,
    Webp,
    #[serde(alias = "heif")]
    Heic,
    Avif,
    Svg,
    Zip,
}

impl Format {
    /// Formato según la extensión (sin distinguir mayúsculas); `None` si no se conoce.
    pub fn from_path(path: &Path) -> Option<Format> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "pdf" => Format::Pdf,
            "doc" => Format::Doc,
            "docx" => Format::Docx,
            "odt" => Format::Odt,
            "rtf" => Format::Rtf,
            "txt" => Format::Txt,
            "hwp" => Format::Hwp,
            "epub" => Format::Epub,
            "pages" => Format::Pages,
            "xls" => Format::Xls,
            "xlsx" => Format::Xlsx,
            "ods" => Format::Ods,
            "csv" => Format::Csv,
            "tsv" => Format::Tsv,
            "ppt" => Format::Ppt,
            "pptx" => Format::Pptx,
            "odp" => Format::Odp,
            "html" | "htm" => Format::Html,
            "jpg" | "jpeg" | "jfif" => Format::Jpg,
            "png" => Format::Png,
            "gif" => Format::Gif,
            "bmp" => Format::Bmp,
            "tif" | "tiff" => Format::Tiff,
            "webp" => Format::Webp,
            "heic" | "heif" => Format::Heic,
            "avif" => Format::Avif,
            "svg" => Format::Svg,
            "zip" => Format::Zip,
            _ => return None,
        })
    }

    /// Extensión canónica en minúsculas, sin punto.
    pub fn extension(&self) -> &'static str {
        match self {
            Format::Pdf => "pdf",
            Format::Doc => "doc",
            Format::Docx => "docx",
            Format::Odt => "odt",
            Format::Rtf => "rtf",
            Format::Txt => "txt",
            Format::Hwp => "hwp",
            Format::Epub => "epub",
            Format::Pages => "pages",
            Format::Xls => "xls",
            Format::Xlsx => "xlsx",
            Format::Ods => "ods",
            Format::Csv => "csv",
            Format::Tsv => "tsv",
            Format::Ppt => "ppt",
            Format::Pptx => "pptx",
            Format::Odp => "odp",
            Format::Html => "html",
            Format::Jpg => "jpg",
            Format::Png => "png",
            Format::Gif => "gif",
            Format::Bmp => "bmp",
            Format::Tiff => "tiff",
            Format::Webp => "webp",
            Format::Heic => "heic",
            Format::Avif => "avif",
            Format::Svg => "svg",
            Format::Zip => "zip",
        }
    }

    /// Formatos de oficina (documento, hoja o presentación).
    pub fn is_office(&self) -> bool {
        matches!(
            self,
            Format::Doc
                | Format::Docx
                | Format::Odt
                | Format::Rtf
                | Format::Xls
                | Format::Xlsx
                | Format::Ods
                | Format::Ppt
                | Format::Pptx
                | Format::Odp
        )
    }
}
