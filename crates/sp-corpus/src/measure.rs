//! Medidas de fidelidad de PDF → Word (spec 2026-12-08 §6.2): orden de lectura, posición de las
//! palabras, celdas rotas e imágenes.
//!
//! El orden de referencia sale de la geometría del PDF original (líneas de arriba abajo, palabras
//! de izquierda a derecha, con el tokenizador de `sp-reflow`), no del flujo de texto del PDF, que
//! en documentos exportados desde Excel no sigue la lectura.

use crate::text::{normalize, words};
use sp_core::{ErrorCode, SpError, SpResult};
use sp_pdf::PdfDoc;
use std::io::Read;
use std::path::Path;

/// Palabra de una página con su posición (centro de la caja, pt).
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub key: String,
    pub x: f32,
    pub y: f32,
}

/// Palabras normalizadas de la página `i` en orden de lectura geométrico.
///
/// # Errors
/// Los de la extracción de la página.
pub fn page_words(doc: &PdfDoc<'_>, i: usize) -> SpResult<Vec<Placed>> {
    let page = doc.extract_page_without_images(i)?;
    let lines = sp_reflow::lines(sp_reflow::words(&page.glyphs));
    Ok(lines
        .iter()
        .flat_map(|l| &l.words)
        .filter_map(|w| {
            normalize(&w.text).map(|key| Placed {
                key,
                x: (w.bbox.x0 + w.bbox.x1) / 2.0,
                y: (w.bbox.y0 + w.bbox.y1) / 2.0,
            })
        })
        .collect())
}

/// Pares (índice en `a`, índice en `b`) de una subsecuencia común más larga.
fn lcs_pairs(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    // Tabla de sufijos: dp[i][j] = LCS de a[i..] y b[j..].
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// Fracción (0–1) de la referencia que aparece en el mismo orden en la salida: longitud de la
/// subsecuencia común más larga / longitud de la referencia. Referencia vacía: 1.
#[must_use]
pub fn reading_order(reference: &[String], output: &[String]) -> f64 {
    if reference.is_empty() {
        return 1.0;
    }
    lcs_pairs(reference, output).len() as f64 / reference.len() as f64
}

/// Distancia media y máxima (pt) entre cada palabra de `a` y la misma palabra emparejada en orden
/// en `b`; `None` si ninguna se empareja.
#[must_use]
pub fn displacement(a: &[Placed], b: &[Placed]) -> Option<(f32, f32)> {
    let ka: Vec<String> = a.iter().map(|p| p.key.clone()).collect();
    let kb: Vec<String> = b.iter().map(|p| p.key.clone()).collect();
    let pairs = lcs_pairs(&ka, &kb);
    if pairs.is_empty() {
        return None;
    }
    let d: Vec<f32> = pairs
        .iter()
        .map(|&(i, j)| (a[i].x - b[j].x).hypot(a[i].y - b[j].y))
        .collect();
    let mean = d.iter().sum::<f32>() / d.len() as f32;
    Some((mean, d.iter().copied().fold(0.0, f32::max)))
}

/// Por página de `a`, [`displacement`] frente a la misma página de `b` (`None` si `b` no la
/// tiene o no se empareja nada).
///
/// # Errors
/// Los de la extracción.
pub fn word_positions(a: &PdfDoc<'_>, b: &PdfDoc<'_>) -> SpResult<Vec<Option<(f32, f32)>>> {
    (0..a.page_count())
        .map(|i| {
            if i >= b.page_count() {
                return Ok(None);
            }
            Ok(displacement(&page_words(a, i)?, &page_words(b, i)?))
        })
        .collect()
}

fn bad(detail: impl Into<String>) -> SpError {
    SpError::with_detail(ErrorCode::InvalidOutput, detail)
}

fn document_xml(docx: &Path) -> SpResult<String> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(docx)?).map_err(|e| bad(e.to_string()))?;
    let mut s = String::new();
    z.by_name("word/document.xml")
        .map_err(|e| bad(e.to_string()))?
        .read_to_string(&mut s)?;
    Ok(s)
}

/// Celdas (`w:tc`) cuyo texto, sin blancos, es un solo carácter: síntoma de texto partido por las
/// columnas de una tabla.
///
/// # Errors
/// Si el docx no se puede leer.
pub fn single_letter_cells(docx: &Path) -> SpResult<usize> {
    let xml = document_xml(docx)?;
    let doc = roxmltree::Document::parse(&xml).map_err(|e| bad(e.to_string()))?;
    Ok(doc
        .descendants()
        .filter(|n| n.tag_name().name() == "tc")
        .filter(|tc| {
            tc.descendants()
                .filter(|n| n.tag_name().name() == "t")
                .filter_map(|n| n.text())
                .flat_map(str::chars)
                .filter(|c| !c.is_whitespace())
                .count()
                == 1
        })
        .count())
}

/// Imágenes del cuerpo (`pic:pic`; las formas de `w:drawing` sin imagen no cuentan).
///
/// # Errors
/// Si el docx no se puede leer.
pub fn image_count(docx: &Path) -> SpResult<usize> {
    Ok(document_xml(docx)?.matches("<pic:pic>").count())
}

/// Palabras normalizadas de los párrafos del docx, en orden del documento.
///
/// # Errors
/// Si el docx no se puede leer.
pub fn docx_words(docx: &Path) -> SpResult<Vec<String>> {
    Ok(crate::ooxml::docx_paragraphs(docx)?
        .iter()
        .flat_map(|p| words(&p.text).collect::<Vec<_>>())
        .collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_string()).collect()
    }

    #[test]
    fn reading_order_is_lcs_over_reference() {
        assert!(
            (reading_order(&s(&["a", "b", "c"]), &s(&["a", "c", "b"])) - 2.0 / 3.0).abs() < 1e-9
        );
        assert!((reading_order(&s(&["a", "b", "c"]), &s(&["a", "b", "c"])) - 1.0).abs() < 1e-9);
        assert!((reading_order(&s(&["a", "b"]), &s(&[])) - 0.0).abs() < 1e-9);
        assert!((reading_order(&[], &s(&["a"])) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn displacement_pairs_words_in_order() {
        let p = |k: &str, x: f32, y: f32| Placed {
            key: k.into(),
            x,
            y,
        };
        let a = [p("uno", 0.0, 0.0), p("dos", 10.0, 0.0)];
        let b = [p("uno", 3.0, 4.0), p("dos", 10.0, 0.0), p("tres", 0.0, 0.0)];
        let (mean, max) = displacement(&a, &b).unwrap();
        assert!((mean - 2.5).abs() < 1e-4);
        assert!((max - 5.0).abs() < 1e-4);
        assert_eq!(displacement(&a, &[]), None);
    }

    /// docx mínimo con `body` como contenido de `w:body`.
    fn docx_with(dir: &Path, body: &str) -> std::path::PathBuf {
        use std::io::Write as _;
        let path = dir.join("t.docx");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        z.start_file(
            "word/document.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        write!(
            z,
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><w:body>{body}</w:body></w:document>"#
        )
        .unwrap();
        z.finish().unwrap();
        path
    }

    #[test]
    fn counts_single_letter_cells_and_images() {
        let dir = std::env::temp_dir().join(format!("sp-corpus-measure-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cell = |t: &str| format!("<w:tc><w:p><w:r><w:t> {t} </w:t></w:r></w:p></w:tc>");
        let body = format!(
            concat!(
                "<w:tbl><w:tr>{}{}{}</w:tr></w:tbl><w:p><w:r><w:drawing><pic:pic></pic:pic>",
                "</w:drawing></w:r><w:r><w:drawing><wps:wsp></wps:wsp></w:drawing></w:r></w:p>"
            ),
            cell("P"),
            cell("."),
            cell("Total")
        );
        let docx = docx_with(&dir, &body);
        assert_eq!(single_letter_cells(&docx).unwrap(), 2);
        assert_eq!(image_count(&docx).unwrap(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
