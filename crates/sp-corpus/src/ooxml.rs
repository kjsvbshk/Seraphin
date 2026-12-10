//! Lectura de las salidas de Office (ZIP + XML; calamine para los valores del xlsx).

use calamine::{Data, Reader, Xlsx, open_workbook};
use sp_core::{ErrorCode, SpError, SpResult};
use std::io::Read;
use std::path::Path;

fn bad(detail: impl Into<String>) -> SpError {
    SpError::with_detail(ErrorCode::InvalidOutput, detail)
}

fn entry(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> SpResult<String> {
    let mut s = String::new();
    zip.by_name(name)
        .map_err(|e| bad(format!("{name}: {e}")))?
        .read_to_string(&mut s)?;
    Ok(s)
}

fn open_zip(path: &Path) -> SpResult<zip::ZipArchive<std::fs::File>> {
    zip::ZipArchive::new(std::fs::File::open(path)?).map_err(|e| bad(e.to_string()))
}

fn parse(xml: &str) -> SpResult<roxmltree::Document<'_>> {
    roxmltree::Document::parse(xml).map_err(|e| bad(e.to_string()))
}

/// Texto de un párrafo (`w:p` o `a:p`): `t` concatenados; `tab`, `br` y `cr` como espacio.
fn paragraph_text(p: roxmltree::Node<'_, '_>) -> String {
    let mut s = String::new();
    for n in p.descendants() {
        match n.tag_name().name() {
            "t" => s.push_str(n.text().unwrap_or_default()),
            "tab" | "br" | "cr" => s.push(' '),
            _ => {}
        }
    }
    s
}

/// Párrafo del cuerpo de un docx.
#[derive(Debug, Clone)]
pub struct DocxParagraph {
    pub text: String,
    /// Dentro de una tabla (`w:tc`).
    pub in_table: bool,
}

/// Párrafos de `word/document.xml`, en orden (los de las celdas incluidos).
pub fn docx_paragraphs(path: &Path) -> SpResult<Vec<DocxParagraph>> {
    let mut z = open_zip(path)?;
    let xml = entry(&mut z, "word/document.xml")?;
    let doc = parse(&xml)?;
    Ok(doc
        .descendants()
        .filter(|n| n.tag_name().name() == "p")
        // Un párrafo anidado (p. ej. en un cuadro de texto) ya cuenta en su párrafo exterior.
        .filter(|n| !n.ancestors().skip(1).any(|a| a.tag_name().name() == "p"))
        .map(|p| DocxParagraph {
            text: paragraph_text(p),
            in_table: p.ancestors().any(|a| a.tag_name().name() == "tc"),
        })
        .collect())
}

/// Párrafo del cuerpo (fuera de tablas) que solo es un número de página: dígitos o romanos en
/// minúscula.
pub fn is_page_number(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty()
        && t.chars().count() <= 6
        && (t.chars().all(|c| c.is_ascii_digit()) || t.chars().all(|c| "ivxlc".contains(c)))
}

/// Texto de cada diapositiva de un pptx (`ppt/slides/slideN.xml`, en orden de N).
pub fn pptx_slides(path: &Path) -> SpResult<Vec<String>> {
    let mut z = open_zip(path)?;
    let mut names: Vec<(u32, String)> = z
        .file_names()
        .filter_map(|n| {
            let n = n.ok()?;
            let num = n.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?;
            Some((num.parse().ok()?, n.to_string()))
        })
        .collect();
    names.sort();
    let mut out = Vec::with_capacity(names.len());
    for (_, name) in names {
        let xml = entry(&mut z, &name)?;
        let doc = parse(&xml)?;
        let mut s = String::new();
        for p in doc.descendants().filter(|n| n.tag_name().name() == "p") {
            s.push_str(&paragraph_text(p));
            s.push(' ');
        }
        out.push(s);
    }
    Ok(out)
}

/// Contenido de una hoja: textos y números.
#[derive(Debug, Clone, Default)]
pub struct Sheet {
    pub name: String,
    pub strings: Vec<String>,
    pub numbers: Vec<f64>,
}

/// Hojas del libro con sus celdas (textos y números por separado).
pub fn xlsx_sheets(path: &Path) -> SpResult<Vec<Sheet>> {
    let mut wb: Xlsx<_> =
        open_workbook(path).map_err(|e: calamine::XlsxError| bad(e.to_string()))?;
    let mut out = Vec::new();
    for name in wb.sheet_names() {
        let range = wb
            .worksheet_range(&name)
            .map_err(|e| bad(format!("{name}: {e}")))?;
        let mut sheet = Sheet {
            name,
            ..Sheet::default()
        };
        for (_, _, d) in range.used_cells() {
            match d {
                Data::Int(i) => sheet.numbers.push(*i as f64),
                Data::Float(f) => sheet.numbers.push(*f),
                Data::String(s) => sheet.strings.push(s.clone()),
                Data::Bool(b) => sheet.strings.push(b.to_string()),
                Data::DateTime(_)
                | Data::DateTimeIso(_)
                | Data::DurationIso(_)
                | Data::Error(_)
                | Data::Empty => {}
            }
        }
        out.push(sheet);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_number_paragraphs() {
        assert!(is_page_number(" 12 "));
        assert!(is_page_number("xiv"));
        assert!(!is_page_number("12 de 30"));
        assert!(!is_page_number(""));
        assert!(!is_page_number("Total"));
    }
}
