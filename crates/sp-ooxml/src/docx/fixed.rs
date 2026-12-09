//! Páginas fijas (spec 2026-12-08 §6.7; mecanismo (a) de la tarea 7 del plan): cada página fija
//! es una sección de su tamaño, sin márgenes, con todo en su posición del PDF:
//! - el texto, en marcos (`w:framePr`, un párrafo por bloque, línea a línea con `w:br`);
//! - las tablas, flotantes (`w:tblpPr`) y sin escalar;
//! - imágenes, casillas, recuadros y rayas, anclados a la página (`wp:anchor`), todos en un
//!   párrafo mínimo al principio de la página.
//!
//! Así el texto sigue siendo párrafos y las tablas tablas (editables sin abrir cuadros de texto).

use std::fmt::Write as _;
use std::io::{Seek, Write};

use sp_core::SpResult;
use sp_pdf::{ImageObj, Rect, Rgba};
use sp_reflow::{Align, Block, DocItem, Shape, ShapeKind};

use super::{
    DocxWriter, MAX_PAGE_TWIPS, MIN_PAGE_TWIPS, Prev, RunStyle, Runs, TWIPS_PER_PT, block_size,
    emu, jc, twips,
};
use crate::pptx::xml_escape;

/// Descendente (em) que deja una línea de alto exacto bajo su línea base: el marco se coloca
/// para que la primera línea base caiga en la del PDF.
pub(super) const FIXED_DESCENT_EM: f32 = 0.22;
/// Holgura del ancho de un marco sobre el del texto del PDF (la fuente sustituta puede ser más
/// ancha; sin holgura, la última palabra de una línea bajaría a otra).
const FRAME_SLACK: f32 = 0.15;
const FRAME_PAD_PT: f32 = 6.0;
/// Primer `docPr` de las formas (las imágenes usan su número de medio, empezando en 1).
const SHAPE_ID_BASE: usize = 100_000;
/// Orden de apilado de las imágenes: por encima de todas las formas.
const IMAGE_Z_BASE: usize = 2 * SHAPE_ID_BASE;

/// Párrafo mínimo (1 pt) para anclas y cierres de sección.
const MIN_PPR: &str = concat!(
    r#"<w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/>"#,
    r#"<w:rPr><w:sz w:val="2"/><w:szCs w:val="2"/></w:rPr>"#,
);

/// `w:sectPr` de una página fija de `w` × `h` pt.
pub(super) fn fixed_sect(w: f32, h: f32) -> String {
    let page = |pt: f32| twips(pt).clamp(MIN_PAGE_TWIPS, MAX_PAGE_TWIPS);
    let (pw, ph) = (page(w), page(h));
    let orient = if pw > ph {
        r#" w:orient="landscape""#
    } else {
        ""
    };
    format!(
        concat!(
            r#"<w:sectPr><w:pgSz w:w="{pw}" w:h="{ph}"{orient}/>"#,
            r#"<w:pgMar w:top="0" w:right="0" w:bottom="0" w:left="0" w:header="0" w:footer="0" w:gutter="0"/>"#,
            r#"<w:cols w:space="720"/></w:sectPr>"#
        ),
        pw = pw,
        ph = ph,
        orient = orient
    )
}

fn hex(Rgba(r, g, b, _): Rgba) -> String {
    format!("{r:02X}{g:02X}{b:02X}")
}

/// Twips de una coordenada de página (las negativas, a 0).
fn pos(pt: f32) -> u32 {
    twips(pt.max(0.0))
}

impl<W: Write + Seek> DocxWriter<'_, W> {
    /// Cierra la sección en curso con un párrafo mínimo que lleva su `w:sectPr`.
    fn close_section(&mut self, sect: &str) {
        let _ = write!(self.body, "<w:p>{MIN_PPR}{sect}</w:pPr></w:p>");
        self.section_start = self.body.len();
        self.after_table = false;
    }

    /// Empieza una página fija de `size` (pt): cierra la sección de texto que fluye si tiene algo.
    pub(super) fn begin_fixed(&mut self, size: (f32, f32)) {
        self.lists.close();
        if self.body.len() > self.section_start {
            let sect = self.flow_sect();
            self.close_section(&sect);
        }
        self.fixed = Some(size);
        self.anchor_at = self.body.len();
        self.page_break = false;
        self.prev = Prev::Unknown;
        self.last_para = None;
        self.prev_baseline = None;
    }

    /// Termina la página fija: sus anclas en un párrafo al principio de la página y, si no es
    /// lo último del documento, su sección (si lo es, su `w:sectPr` es el del cuerpo).
    pub(super) fn end_fixed(&mut self, last: bool) {
        let Some((w, h)) = self.fixed.take() else {
            return;
        };
        if !self.anchors.is_empty() {
            let p = format!("<w:p>{MIN_PPR}</w:pPr>{}</w:p>", self.anchors);
            self.body
                .insert_str(self.anchor_at.min(self.body.len()), &p);
            self.anchors.clear();
        }
        let sect = fixed_sect(w, h);
        if last {
            if self.after_table {
                self.body.push_str(super::SPACER_P);
                self.after_table = false;
            }
            self.final_sect = Some(sect);
        } else {
            self.close_section(&sect);
        }
        self.prev = Prev::Unknown;
        self.page_break = false;
    }

    /// Un elemento de una página fija, en su posición.
    pub(super) fn fixed_item(&mut self, it: &DocItem) -> SpResult<()> {
        if !matches!(it, DocItem::Table(_)) && self.after_table {
            self.after_table = false;
        }
        match it {
            DocItem::Heading { block, .. } | DocItem::Paragraph(block) | DocItem::Code(block) => {
                self.frame(block, None);
            }
            DocItem::ListItem {
                marker,
                marker_x,
                block,
                ..
            } => self.frame(block, marker.as_deref().map(|m| (m, *marker_x))),
            DocItem::Tabbed { rows, .. } => {
                for l in rows.iter().flat_map(|(a, b)| [a, b]) {
                    let b = Block {
                        bbox: l.bbox,
                        lines: vec![l.clone()],
                        align: Align::Left,
                    };
                    self.frame(&b, None);
                }
            }
            DocItem::Table(t) => self.table(t),
            DocItem::Image(img) => self.anchor_image(img)?,
            DocItem::Rule {
                x0,
                x1,
                y,
                width,
                color,
            } => self.anchor_shape(&Shape {
                bbox: Rect {
                    x0: *x0,
                    y0: *y,
                    x1: *x1,
                    y1: *y,
                },
                kind: ShapeKind::Line,
                fill: None,
                stroke: Some((*width, *color)),
            }),
            DocItem::Shape(s) => self.anchor_shape(s),
            DocItem::Columns { cols, .. } => {
                for it in cols.iter().flatten() {
                    self.fixed_item(it)?;
                }
            }
            DocItem::PageBreak => {}
        }
        Ok(())
    }

    /// Bloque de texto en un marco: x del PDF (la de la viñeta si la hay), primera línea base en
    /// la del PDF, líneas como en el PDF e interlineado exacto.
    fn frame(&mut self, b: &Block, marker: Option<(&str, Option<f32>)>) {
        let mut runs = Runs::default();
        for (i, l) in b.lines.iter().enumerate() {
            if i > 0 {
                runs.br();
            }
            runs.line(l, None);
        }
        let Some(first) = b
            .lines
            .iter()
            .find(|l| !l.words.is_empty())
            .map(|l| l.baseline)
        else {
            return;
        };
        if runs.is_empty() && marker.is_none() {
            return;
        }
        let size = block_size(b).unwrap_or(10.0);
        let line_tw = self.line_spacing(b).max(twips(size));
        let line = line_tw as f32 / TWIPS_PER_PT;
        let y = first - line + FIXED_DESCENT_EM * size;
        let text_x = b.bbox.x0;
        let mark_x = marker
            .and_then(|(_, x)| x)
            .filter(|x| *x < text_x)
            .unwrap_or(text_x);
        let width = (b.bbox.x1 - mark_x).max(1.0) * (1.0 + FRAME_SLACK) + FRAME_PAD_PT;
        let align = match b.align {
            Align::Center => Align::Center,
            Align::Right => Align::Right,
            _ => Align::Left,
        };
        let x = match align {
            Align::Center => (b.bbox.x0 + b.bbox.x1) / 2.0 - width / 2.0,
            Align::Right => b.bbox.x1 - width,
            _ => mark_x,
        };
        let body = &mut self.body;
        let _ = write!(
            body,
            r#"<w:p><w:pPr><w:framePr w:w="{}" w:wrap="around" w:hAnchor="page" w:vAnchor="page" w:x="{}" w:y="{}"/>"#,
            twips(width),
            pos(x),
            pos(y)
        );
        if marker.is_some() && text_x > mark_x {
            let _ = write!(
                body,
                r#"<w:tabs><w:tab w:val="left" w:pos="{}"/></w:tabs>"#,
                twips(text_x - mark_x)
            );
        }
        let _ = write!(
            body,
            r#"<w:spacing w:before="0" w:after="0" w:line="{line_tw}" w:lineRule="exact"/><w:jc w:val="{}"/></w:pPr>"#,
            jc(align)
        );
        if let Some((m, _)) = marker {
            let span = b
                .lines
                .iter()
                .flat_map(|l| &l.words)
                .flat_map(|w| &w.spans)
                .next();
            body.push_str("<w:r>");
            if let Some(s) = span {
                RunStyle::of(s).rpr(body);
            }
            let _ = write!(
                body,
                r#"<w:t xml:space="preserve">{}</w:t><w:tab/></w:r>"#,
                xml_escape(m)
            );
        }
        runs.write(body);
        body.push_str("</w:p>");
    }

    /// Ancla de página: `graphic` dentro de `wp:anchor` en (x, y) con tamaño (cx, cy) EMU.
    fn anchor(
        &mut self,
        (x, y): (f32, f32),
        (cx, cy): (u64, u64),
        (id, z): (usize, usize),
        behind: bool,
        graphic: &str,
    ) {
        let _ = write!(
            self.anchors,
            concat!(
                r#"<w:r><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" "#,
                r#"relativeHeight="{z}" behindDoc="{behind}" locked="0" layoutInCell="1" allowOverlap="1">"#,
                r#"<wp:simplePos x="0" y="0"/>"#,
                r#"<wp:positionH relativeFrom="page"><wp:posOffset>{x}</wp:posOffset></wp:positionH>"#,
                r#"<wp:positionV relativeFrom="page"><wp:posOffset>{y}</wp:posOffset></wp:positionV>"#,
                r#"<wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/>"#,
                r#"<wp:docPr id="{id}" name="Forma {id}"/><wp:cNvGraphicFramePr/>{graphic}"#,
                r#"</wp:anchor></w:drawing></w:r>"#
            ),
            id = id,
            z = z,
            behind = u8::from(behind),
            x = emu(x.max(0.0)),
            y = emu(y.max(0.0)),
            cx = cx,
            cy = cy,
            graphic = graphic,
        );
    }

    fn anchor_image(&mut self, img: &ImageObj) -> SpResult<()> {
        if img.png.is_empty() {
            return Ok(());
        }
        let (w, h) = (img.bbox.width().max(1.0), img.bbox.height().max(1.0));
        let (cx, cy) = (emu(w), emu(h));
        let (n, name, rid) = self.add_png(&img.png)?;
        let graphic = format!(
            concat!(
                r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
                r#"<pic:pic><pic:nvPicPr><pic:cNvPr id="{n}" name="{name}"/><pic:cNvPicPr/></pic:nvPicPr>"#,
                r#"<pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
                r#"<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>"#,
                r#"</pic:pic></a:graphicData></a:graphic>"#
            ),
            n = n,
            name = name,
            rid = rid,
            cx = cx,
            cy = cy
        );
        // Detrás del texto (un fondo o una trama no lo tapan) y encima de las formas.
        self.anchor(
            (img.bbox.x0, img.bbox.y0),
            (cx, cy),
            (n, IMAGE_Z_BASE + n),
            true,
            &graphic,
        );
        Ok(())
    }

    /// Casilla, recuadro o raya, detrás del texto.
    fn anchor_shape(&mut self, s: &Shape) {
        self.shapes += 1;
        let id = SHAPE_ID_BASE + self.shapes;
        let b = s.bbox;
        let (mut x, mut y, mut w, mut h) = (b.x0, b.y0, b.width(), b.height());
        let prst = match s.kind {
            ShapeKind::Rect => "rect",
            ShapeKind::RoundRect => "roundRect",
            ShapeKind::Line => {
                // Raya horizontal o vertical: sobre su eje, sin alto o sin ancho.
                if w >= h {
                    y = (b.y0 + b.y1) / 2.0;
                    h = 0.0;
                } else {
                    x = (b.x0 + b.x1) / 2.0;
                    w = 0.0;
                }
                "line"
            }
        };
        let fill = s.fill.map_or_else(
            || "<a:noFill/>".to_string(),
            |c| {
                format!(
                    r#"<a:solidFill><a:srgbClr val="{}"/></a:solidFill>"#,
                    hex(c)
                )
            },
        );
        let ln = s.stroke.map_or_else(
            || "<a:ln><a:noFill/></a:ln>".to_string(),
            |(wd, c)| {
                format!(
                    r#"<a:ln w="{}"><a:solidFill><a:srgbClr val="{}"/></a:solidFill></a:ln>"#,
                    emu(wd),
                    hex(c)
                )
            },
        );
        let (cx, cy) = (emu(w), emu(h));
        let graphic = format!(
            concat!(
                r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
                r#"<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>"#,
                r#"<a:prstGeom prst="{prst}"><a:avLst/></a:prstGeom>{fill}{ln}</wps:spPr><wps:bodyPr/></wps:wsp>"#,
                r#"</a:graphicData></a:graphic>"#
            ),
            cx = cx,
            cy = cy,
            prst = prst,
            fill = fill,
            ln = ln
        );
        self.anchor((x, y), (cx, cy), (id, id), true, &graphic);
    }
}
