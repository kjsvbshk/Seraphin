//! Lo que se le puede pedir a un documento.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;

use crate::annotate::{Annotation, AnnotationRef};
use crate::compose::Compose;
use crate::edittext::TextEdit;
use crate::elements::{Box2, Placed};
use crate::redact::RedactArea;

/// Una operación sobre un PDF. En JSON: `{ "op": "protect", "new_password": "…" }`.
#[derive(Clone, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum DocOp {
    /// Cifrar con AES-256; la misma contraseña abre y da los permisos.
    Protect { new_password: String },
    /// Quitar la contraseña y las restricciones.
    Unlock,
    /// Fundir anotaciones y campos de formulario con la página.
    Flatten,
    /// Numerar páginas.
    PageNumbers(PageNumbers),
    /// Texto o imagen encima de las páginas.
    Watermark(Watermark),
    /// Reducir el tamaño.
    Compress { level: Level },
    /// Poner texto, imágenes y dibujos sobre las páginas.
    Edit { items: Vec<Placed> },
    /// Firmar: como [`DocOp::Edit`], pero solo con imágenes.
    Sign { items: Vec<Placed> },
    /// Recortar: dejar visible solo `area`, en coordenadas del visor de la página `reference`
    /// (base 1; si falta, la primera de `pages`). Cada página elegida se recorta por la misma
    /// fracción de su zona visible. Mide al menos 10 × 10.
    Crop {
        area: Box2,
        /// Rangos de páginas; `None` = todas.
        #[serde(default)]
        pages: Option<String>,
        #[serde(default)]
        reference: Option<u32>,
    },
    /// Redactar: quitar de verdad lo que hay en cada zona. La copia es solo la imagen de cada
    /// página; con `keep_text`, las páginas sin zonas conservan su texto en lo posible (sin la
    /// misma seguridad).
    Redact {
        areas: Vec<RedactArea>,
        #[serde(default)]
        keep_text: bool,
    },
    /// Aplicar la redacción: como [`Redact`](Self::Redact), con las zonas de las marcas de
    /// redacción (`/Redact`) que el PDF ya trae más las de `areas`.
    ApplyRedactions {
        #[serde(default)]
        areas: Vec<RedactArea>,
        #[serde(default)]
        keep_text: bool,
    },
    /// Rellenar el formulario: cambia solo los campos de `values` (por su id, ver
    /// [`list_fields`](crate::list_fields)); con `flatten`, además los funde con la página.
    FillForm {
        values: BTreeMap<String, Vec<String>>,
        #[serde(default)]
        flatten: bool,
    },
    /// Anotar: crear las anotaciones de `add` y quitar las de `remove` (ver
    /// [`list_annotations`](crate::list_annotations)).
    Annotate {
        #[serde(default)]
        add: Vec<Annotation>,
        #[serde(default)]
        remove: Vec<AnnotationRef>,
    },
    /// Convertir a PDF/A-2b (archivo a largo plazo). Sin opciones: lo que no se puede llevar a
    /// PDF/A con seguridad se rechaza diciendo por qué.
    PdfA,
    /// Firma digital PAdES con el certificado de [`Request::certificate`](crate::Request): una
    /// actualización incremental que deja intactos los bytes del original (y sus firmas). Con
    /// `field`, recuadro visible donde se ve en el visor: un [`Element::Image`](crate::Element)
    /// (con la imagen de firma) o un [`Element::Rect`](crate::Element) (sin imagen; su borde y
    /// relleno); sin él, firma invisible. `reason` y `location` van en la firma, no en el
    /// recuadro.
    DigitalSign {
        #[serde(default)]
        field: Option<Placed>,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default)]
        location: Option<String>,
    },
    /// Editar el texto que ya trae el PDF: cada párrafo de `edits` se quita de la copia (no queda
    /// tapado) y en su caja se escribe el nuevo. Ver [`TextEdit`].
    EditText { edits: Vec<TextEdit> },
    /// Varias cosas en una sola copia: las páginas y, después, pasos de editar texto, Editar,
    /// marca de agua, números y anotaciones. Ver [`Compose`].
    Compose(Compose),
}

/// A mano: nunca imprime contraseñas.
impl fmt::Debug for DocOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protect { .. } => f.write_str("Protect { new_password: … }"),
            Self::Unlock => f.write_str("Unlock"),
            Self::Flatten => f.write_str("Flatten"),
            Self::PageNumbers(numbers) => f.debug_tuple("PageNumbers").field(numbers).finish(),
            Self::Watermark(mark) => f.debug_tuple("Watermark").field(mark).finish(),
            Self::Compress { level } => f.debug_struct("Compress").field("level", level).finish(),
            // Sin el contenido: lo que se escribe y se dibuja es del usuario.
            Self::Edit { items } => write!(f, "Edit {{ items: {} }}", items.len()),
            Self::Sign { items } => write!(f, "Sign {{ items: {} }}", items.len()),
            Self::EditText { edits } => write!(f, "EditText {{ edits: {} }}", edits.len()),
            Self::Crop {
                area,
                pages,
                reference,
            } => f
                .debug_struct("Crop")
                .field("area", area)
                .field("pages", pages)
                .field("reference", reference)
                .finish(),
            Self::Redact { areas, keep_text } => write!(
                f,
                "Redact {{ areas: {}, keep_text: {keep_text} }}",
                areas.len()
            ),
            Self::ApplyRedactions { areas, keep_text } => write!(
                f,
                "ApplyRedactions {{ areas: {}, keep_text: {keep_text} }}",
                areas.len()
            ),
            // Sin nombres ni valores: son contenido del usuario.
            Self::FillForm { values, flatten } => write!(
                f,
                "FillForm {{ values: {}, flatten: {flatten} }}",
                values.len()
            ),
            // Sin lo escrito ni lo marcado.
            Self::Annotate { add, remove } => write!(
                f,
                "Annotate {{ add: {}, remove: {} }}",
                add.len(),
                remove.len()
            ),
            Self::PdfA => f.write_str("PdfA"),
            // Sin el motivo ni el lugar: los escribe el usuario.
            Self::DigitalSign {
                field,
                reason,
                location,
            } => write!(
                f,
                "DigitalSign {{ visible: {}, reason: {}, location: {} }}",
                field.is_some(),
                reason.is_some(),
                location.is_some()
            ),
            // Cada paso se imprime como él solo.
            Self::Compose(plan) => f.debug_tuple("Compose").field(plan).finish(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

/// Distancia al borde: 10, 30 o 60 puntos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Margin {
    Small,
    Medium,
    Large,
}

/// «3» o «3 de 12».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Number,
    OfTotal,
}

/// Cómo numerar las páginas.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PageNumbers {
    pub position: Position,
    pub margin: Margin,
    pub format: Format,
    /// Primer número.
    #[serde(default = "first_number")]
    pub start: u32,
    /// Rangos de páginas; `None` = todas.
    #[serde(default)]
    pub pages: Option<String>,
}

fn first_number() -> u32 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ink {
    Gray,
    Black,
    Red,
    /// `#722f38`.
    Wine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Center,
    Tile,
}

/// Una marca de agua.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Watermark {
    pub content: Content,
    pub layout: Layout,
    /// 0 o 45 grados.
    pub angle: u16,
    /// De 10 a 100.
    pub opacity: u8,
    /// Rangos de páginas; `None` = todas.
    #[serde(default)]
    pub pages: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Content {
    /// `size_pt` de 12 a 200.
    Text {
        text: String,
        size_pt: f32,
        ink: Ink,
    },
    /// De 10 a 100 % del ancho visible; la imagen es la primera de
    /// [`Request::images`](crate::Request::images).
    Image { width_percent: u8 },
}

/// Cuánto comprimir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Normal,
    Strong,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// La forma en que llegan desde la interfaz.
    #[test]
    fn deserializes_every_operation() {
        let parse = |json: &str| serde_json::from_str::<DocOp>(json).unwrap();

        assert!(matches!(
            parse(r#"{"op":"protect","new_password":"x"}"#),
            DocOp::Protect { new_password } if new_password == "x"
        ));
        assert!(matches!(
            parse(r#"{"op":"unlock","password":"x"}"#),
            DocOp::Unlock
        ));
        assert!(matches!(parse(r#"{"op":"flatten"}"#), DocOp::Flatten));
        assert!(matches!(
            parse(
                r#"{"op":"page_numbers","position":"bottom_center","margin":"medium","format":"of_total"}"#
            ),
            DocOp::PageNumbers(PageNumbers {
                start: 1,
                pages: None,
                ..
            })
        ));
        assert!(matches!(
            parse(
                r#"{"op":"watermark","content":{"kind":"image","width_percent":40},"layout":"tile","angle":45,"opacity":30}"#
            ),
            DocOp::Watermark(Watermark {
                content: Content::Image { width_percent: 40 },
                ..
            })
        ));
        assert!(matches!(
            parse(
                r##"{"op":"edit","items":[{"page":1,"element":{"type":"ink","points":[[1,2]],"color":"#000000","width":1}}]}"##
            ),
            DocOp::Edit { items } if items.len() == 1
        ));
        assert!(matches!(
            parse(r#"{"op":"sign","items":[]}"#),
            DocOp::Sign { items } if items.is_empty()
        ));
        assert!(matches!(
            parse(r#"{"op":"redact","areas":[{"page":1,"at":{"x":1,"y":2,"w":3,"h":4}}]}"#),
            DocOp::Redact { areas, keep_text: false } if areas.len() == 1 && areas[0].page == 1
        ));
        assert!(matches!(
            parse(r#"{"op":"fill_form","values":{"a.b":["x"],"c":[]},"flatten":true}"#),
            DocOp::FillForm { values, flatten: true } if values.len() == 2
        ));
        assert!(matches!(
            parse(
                r##"{"op":"annotate","add":[{"page":1,"mark":{"type":"note","at":[1,2],"text":"a","color":"#ffd400"}}],"remove":[{"page":2,"index":0,"key":"ab"}]}"##
            ),
            DocOp::Annotate { add, remove } if add.len() == 1 && remove[0].page == 2
        ));
        assert!(matches!(parse(r#"{"op":"pdf_a"}"#), DocOp::PdfA));
        assert!(matches!(
            parse(r#"{"op":"compress","level":"strong"}"#),
            DocOp::Compress {
                level: Level::Strong
            }
        ));
    }
}
