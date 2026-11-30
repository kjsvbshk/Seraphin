//! Palabras → líneas.

use sp_pdf::Rect;

use crate::Word;
use crate::geom::{Item, group_rows, median, union_all};

/// Huecos entre letras (en em) que pueden ser espaciado de letra; fuera de este margen son
/// glifos que se montan (ligaduras, texto girado) o un salto que no es tracking.
const TRACKING_EM: (f32, f32) = (-0.2, 0.7);

/// Línea de texto: palabras de una misma línea base, de izquierda a derecha.
///
/// Una línea abarca todo el ancho de la página: dos columnas con la misma línea base comparten
/// línea (los bloques las separan después).
///
/// Una línea sin palabras (`words` vacío) solo aparece dentro de un `DocItem::Code`: es una
/// línea en blanco del código recuperada por el paso de línea base (`text()` da `""`; su caja
/// tiene ancho y alto 0). [`lines`] nunca la produce.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub bbox: Rect,
    /// Línea base de la letra más grande (no la de los superíndices).
    pub baseline: f32,
    pub words: Vec<Word>,
}

impl Line {
    /// Texto de la línea con las palabras separadas por un espacio.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (i, w) in self.words.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            out.push_str(&w.text);
        }
        out
    }

    /// Espaciado extra entre letras de la línea, en pt (negativo si van más juntas): la mediana
    /// del hueco entre las cajas de glifos seguidos dentro de cada palabra. La `x` de la caja es
    /// el avance del glifo, así que ese hueco es espaciado añadido. El texto girado no cuenta.
    /// 0 si no hay ningún par.
    #[must_use]
    pub fn tracking(&self) -> f32 {
        let mut gaps: Vec<f32> = self
            .words
            .iter()
            .filter(|w| w.upright)
            .flat_map(|w| {
                let size = w.size();
                let range = TRACKING_EM.0 * size..=TRACKING_EM.1 * size;
                w.char_x().windows(2).filter_map(move |p| {
                    let gap = p[1].0 - p[0].1;
                    (p[1].0 > p[0].0 && range.contains(&gap)).then_some(gap)
                })
            })
            .collect();
        median(&mut gaps).unwrap_or(0.0)
    }

    /// Tamaño de letra de la línea (el de su palabra más grande).
    pub(crate) fn size(&self) -> f32 {
        self.words.iter().map(Word::size).fold(0.0, f32::max)
    }

    /// Línea hecha con `words` (no vacías, de izquierda a derecha) y la línea base dada.
    pub(crate) fn from_words(words: Vec<Word>, baseline: f32) -> Option<Line> {
        let bbox = union_all(words.iter().map(|w| w.bbox))?;
        Some(Line {
            bbox,
            baseline,
            words,
        })
    }
}

/// Agrupa palabras en líneas, de arriba abajo.
///
/// Misma línea si las líneas base distan ≤ 0,3 × tamaño; una palabra de letra < 0,75 × tamaño
/// desplazada ≤ 0,6 × tamaño (superíndice, subíndice) se queda en la línea vecina.
pub fn lines(words: Vec<Word>) -> Vec<Line> {
    let words: Vec<Word> = words.into_iter().filter(|w| !w.spans.is_empty()).collect();
    let items: Vec<Item> = words
        .iter()
        .map(|w| Item {
            baseline: w.baseline(),
            size: w.size(),
            x0: w.bbox.x0,
            x1: w.bbox.x1,
        })
        .collect();
    let rows = group_rows(&items);

    let mut slots: Vec<Option<Word>> = words.into_iter().map(Some).collect();
    rows.into_iter()
        .filter_map(|row| {
            let ws: Vec<Word> = row
                .members
                .iter()
                .filter_map(|&i| slots[i].take())
                .collect();
            Line::from_words(ws, row.baseline)
        })
        .collect()
}
