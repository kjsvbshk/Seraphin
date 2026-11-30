//! Lectura de la salida hOCR de Tesseract. Las coordenadas son píxeles de la imagen leída,
//! con el origen arriba a la izquierda.

use std::fmt;

use roxmltree::{Document, Node, ParsingOptions};
use sp_core::{ErrorCode, SpError, SpResult};

/// Clases de hOCR que Tesseract usa para una línea de texto.
const LINE_CLASSES: [&str; 4] = ["ocr_line", "ocr_header", "ocr_caption", "ocr_textfloat"];

/// Rectángulo en píxeles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PxRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

/// Palabra reconocida. Su `Debug` no muestra el texto: es contenido del documento.
#[derive(Clone, PartialEq)]
pub struct OcrWord {
    pub text: String,
    pub bbox: PxRect,
    /// Confianza de 0 a 100.
    pub conf: f32,
}

impl fmt::Debug for OcrWord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let chars = self.text.chars().count();
        f.debug_struct("OcrWord")
            .field("text", &format_args!("<{chars} caracteres>"))
            .field("bbox", &self.bbox)
            .field("conf", &self.conf)
            .finish()
    }
}

/// Línea reconocida, con al menos una palabra.
#[derive(Debug, Clone, PartialEq)]
pub struct OcrLine {
    pub bbox: PxRect,
    /// Altura `y` de la línea base en el centro de la línea.
    pub baseline: f32,
    /// Tamaño de la letra en píxeles.
    pub x_size: f32,
    pub words: Vec<OcrWord>,
}

/// Líneas de un documento hOCR. Se descartan las palabras vacías, las líneas sin palabras y
/// lo que no traiga caja.
///
/// # Errors
/// `EngineFailed` si no es XML válido.
pub fn parse_hocr(xhtml: &str) -> SpResult<Vec<OcrLine>> {
    // Tesseract escribe un DOCTYPE; `roxmltree` no descarga nada.
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    // El error de `roxmltree` puede repetir texto del documento: no se incluye.
    let doc = Document::parse_with_options(xhtml, options)
        .map_err(|_| SpError::with_detail(ErrorCode::EngineFailed, "hOCR ilegible"))?;
    Ok(doc
        .descendants()
        .filter(|node| LINE_CLASSES.iter().any(|class| has_class(*node, class)))
        .filter_map(parse_line)
        .collect())
}

fn parse_line(node: Node<'_, '_>) -> Option<OcrLine> {
    let bbox = rect(node)?;
    let words: Vec<OcrWord> = node
        .descendants()
        .filter(|child| has_class(*child, "ocrx_word"))
        .filter_map(parse_word)
        .collect();
    if words.is_empty() {
        return None;
    }
    // `baseline m c`: y = m·(x - x0) + c respecto a la esquina inferior izquierda de la caja.
    let offset = numbers::<2>(node, "baseline")
        .map_or(0.0, |[slope, c]| c + slope * (bbox.x1 - bbox.x0) / 2.0);
    let x_size = numbers::<1>(node, "x_size")
        .map(|[size]| size)
        .filter(|size| *size > 0.0)
        .unwrap_or(bbox.y1 - bbox.y0);
    Some(OcrLine {
        bbox,
        baseline: bbox.y1 + offset,
        x_size,
        words,
    })
}

fn parse_word(node: Node<'_, '_>) -> Option<OcrWord> {
    // El texto puede venir dentro de `<strong>` o `<em>`.
    let text: String = node
        .descendants()
        .filter(Node::is_text)
        .filter_map(|child| child.text())
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    Some(OcrWord {
        text: text.to_owned(),
        bbox: rect(node)?,
        conf: numbers::<1>(node, "x_wconf").map_or(0.0, |[conf]| conf.clamp(0.0, 100.0)),
    })
}

fn has_class(node: Node<'_, '_>, class: &str) -> bool {
    node.attribute("class")
        .is_some_and(|classes| classes.split_ascii_whitespace().any(|c| c == class))
}

fn rect(node: Node<'_, '_>) -> Option<PxRect> {
    let [x0, y0, x1, y1] = numbers::<4>(node, "bbox")?;
    // Una caja invertida se endereza.
    Some(PxRect {
        x0: x0.min(x1),
        y0: y0.min(y1),
        x1: x0.max(x1),
        y1: y0.max(y1),
    })
}

/// Los `N` primeros números de la propiedad `key` del atributo `title`
/// (`"bbox 1 2 3 4; x_wconf 95"`). `None` si falta, está incompleta o no son finitos.
fn numbers<const N: usize>(node: Node<'_, '_>, key: &str) -> Option<[f32; N]> {
    let mut values = node.attribute("title")?.split(';').find_map(|property| {
        let mut tokens = property.split_ascii_whitespace();
        (tokens.next() == Some(key)).then_some(tokens)
    })?;
    let mut out = [0.0; N];
    for slot in &mut out {
        *slot = values
            .next()?
            .parse()
            .ok()
            .filter(|v: &f32| v.is_finite())?;
    }
    Some(out)
}
