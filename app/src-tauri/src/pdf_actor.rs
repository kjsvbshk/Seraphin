//! Actor de PDFium: un único hilo dedicado posee el `PdfService` y todos los documentos abiertos.
//!
//! Los `PdfDoc` toman prestado del servicio y no deben cruzar hilos, así que el resto de la app
//! habla con el actor por un canal (`crossbeam_channel`) con respuestas de un solo uso. Las
//! páginas renderizadas (PNG) se guardan en una caché LRU de 40 entradas.
//!
//! [`PdfHandle`] es barato de clonar y también implementa [`PdfInspector`], de modo que la
//! validación de salidas de `ConvertRunner` pasa por el mismo actor.

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use image::ImageEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use lru::LruCache;
use serde::Serialize;
use sp_convert::PdfInspector;
use sp_core::{ErrorCode, SpError, SpResult};
use sp_pdf::{PdfDoc, PdfService};
use sp_reflow::{EditableText, SelectableText, editable_text, selectable_text};
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use uuid::Uuid;

/// Páginas renderizadas que se conservan en caché.
const CACHE_PAGES: usize = 40;

/// Información de un documento abierto, tal como la recibe el frontend.
#[derive(Debug, Clone, Serialize)]
pub struct DocInfo {
    pub doc_id: String,
    pub name: String,
    pub page_count: usize,
    /// Tamaño de cada página en puntos `(ancho, alto)`.
    pub pages: Vec<(f32, f32)>,
}

/// Fallo al renderizar una página.
#[derive(Debug)]
pub enum RenderError {
    /// El documento no está abierto o la página no existe.
    NotFound,
    Failed(SpError),
}

/// Qué páginas de un PDF no tienen texto útil (las que haría falta pasar por OCR).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TextStatus {
    pub page_count: usize,
    /// Índices (desde 0) de las páginas sin texto útil.
    pub pages_without_text: Vec<usize>,
    /// Está cifrado, aunque solo tenga contraseña de propietario: el OCR lo rechaza.
    pub protected: bool,
}

/// Turno de un [`PdfHandle::text_status_with`]: deja de valer en cuanto se pide otro o se
/// cancela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextTicket(u64);

type PngBytes = Arc<Vec<u8>>;

enum Req {
    Open {
        path: PathBuf,
        password: Option<String>,
        reply: Sender<SpResult<DocInfo>>,
    },
    Close {
        doc_id: String,
    },
    Render {
        doc_id: String,
        index: usize,
        width: u32,
        reply: Sender<Result<PngBytes, RenderError>>,
    },
    PageCount {
        path: PathBuf,
        reply: Sender<SpResult<usize>>,
    },
    /// Una página: ¿necesita OCR? Una petición por página para que otras peticiones (render)
    /// se intercalen en el actor.
    PageNeedsOcr {
        doc_id: String,
        index: usize,
        reply: Sender<SpResult<bool>>,
    },
    IsEncrypted {
        doc_id: String,
        reply: Sender<SpResult<bool>>,
    },
    /// El texto seleccionable de una página. Una petición por página, como `PageNeedsOcr`.
    PageText {
        doc_id: String,
        index: usize,
        reply: Sender<SpResult<SelectableText>>,
    },
    /// Los párrafos editables de una página.
    PageBlocks {
        doc_id: String,
        index: usize,
        reply: Sender<SpResult<EditableText>>,
    },
}

/// Asa clonable hacia el hilo de PDFium.
#[derive(Clone)]
pub struct PdfHandle {
    tx: Sender<Req>,
    /// Último turno de detección de texto repartido; lo comparten los clones.
    text_turn: Arc<AtomicU64>,
}

impl std::fmt::Debug for PdfHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfHandle").finish_non_exhaustive()
    }
}

fn gone() -> SpError {
    SpError::with_detail(ErrorCode::EngineFailed, "el motor PDF no responde")
}

impl PdfHandle {
    /// Arranca el hilo actor cargando `pdfium.dll` desde `pdfium_dir`.
    pub fn spawn(pdfium_dir: &Path) -> SpResult<Self> {
        let (tx, rx) = unbounded();
        let (ready_tx, ready_rx) = bounded(1);
        let dir = pdfium_dir.to_path_buf();
        std::thread::Builder::new().name("sp-pdfium".into()).spawn(
            move || match PdfService::new(&dir) {
                Ok(service) => {
                    let _ = ready_tx.send(Ok(()));
                    run(&service, &rx);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            },
        )?;
        ready_rx.recv().map_err(|_| gone())??;
        Ok(Self {
            tx,
            text_turn: Arc::default(),
        })
    }

    pub fn open(&self, path: &Path, password: Option<String>) -> SpResult<DocInfo> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(Req::Open {
                path: path.to_path_buf(),
                password,
                reply,
            })
            .map_err(|_| gone())?;
        rx.recv().map_err(|_| gone())?
    }

    /// Cierra el documento y descarta sus páginas en caché. Un id desconocido se ignora.
    pub fn close(&self, doc_id: &str) {
        let _ = self.tx.send(Req::Close {
            doc_id: doc_id.to_owned(),
        });
    }

    /// PNG de la página `index` con `width` px de ancho.
    pub fn render(&self, doc_id: &str, index: usize, width: u32) -> Result<PngBytes, RenderError> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(Req::Render {
                doc_id: doc_id.to_owned(),
                index,
                width,
                reply,
            })
            .map_err(|_| RenderError::Failed(gone()))?;
        rx.recv().map_err(|_| RenderError::Failed(gone()))?
    }
}

impl PdfHandle {
    /// ¿La página `index` del documento abierto no tiene texto útil?
    pub fn page_needs_ocr(&self, doc_id: &str, index: usize) -> SpResult<bool> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(Req::PageNeedsOcr {
                doc_id: doc_id.to_owned(),
                index,
                reply,
            })
            .map_err(|_| gone())?;
        rx.recv().map_err(|_| gone())?
    }

    /// El texto seleccionable de la página `index` (base 0) de un documento abierto: líneas de
    /// palabras con su caja, en puntos de la página como la enseña el visor.
    ///
    /// # Errors
    /// `Unsupported` si el documento no está abierto o la página no existe; los de PDFium.
    pub fn page_text(&self, doc_id: &str, index: usize) -> SpResult<SelectableText> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(Req::PageText {
                doc_id: doc_id.to_owned(),
                index,
                reply,
            })
            .map_err(|_| gone())?;
        rx.recv().map_err(|_| gone())?
    }

    /// Los párrafos editables de la página `index` (base 0) de un documento abierto, en puntos de
    /// la página como la enseña el visor.
    ///
    /// # Errors
    /// `Unsupported` si el documento no está abierto o la página no existe; los de PDFium.
    pub fn page_blocks(&self, doc_id: &str, index: usize) -> SpResult<EditableText> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(Req::PageBlocks {
                doc_id: doc_id.to_owned(),
                index,
                reply,
            })
            .map_err(|_| gone())?;
        rx.recv().map_err(|_| gone())?
    }

    fn is_encrypted(&self, doc_id: &str) -> SpResult<bool> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(Req::IsEncrypted {
                doc_id: doc_id.to_owned(),
                reply,
            })
            .map_err(|_| gone())?;
        rx.recv().map_err(|_| gone())?
    }

    /// Reserva el turno de una detección nueva: las anteriores terminan con `Cancelled`.
    pub fn begin_text_status(&self) -> TextTicket {
        // `Relaxed`: solo importa el valor del contador, no publica otros datos.
        TextTicket(self.text_turn.fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// Termina las detecciones en curso.
    pub fn cancel_text_status(&self) {
        self.begin_text_status();
    }

    fn check_turn(&self, ticket: TextTicket) -> SpResult<()> {
        if self.text_turn.load(Ordering::Relaxed) == ticket.0 {
            Ok(())
        } else {
            Err(SpError::new(ErrorCode::Cancelled))
        }
    }

    /// Páginas de `path` sin texto útil. La detección no hace OCR: con la contraseña correcta
    /// también se puede mirar un PDF protegido. Una petición al actor por página: el actor
    /// atiende otras entre una y otra, y un error o el fin del recorrido cierra el documento.
    ///
    /// # Errors
    /// `Password`, `CorruptPdf`, o `Cancelled` si entretanto se pide otra detección o se cancela.
    pub fn text_status(&self, path: &Path, password: Option<String>) -> SpResult<TextStatus> {
        self.text_status_with(self.begin_text_status(), path, password)
    }

    /// Como [`text_status`](Self::text_status) con un turno ya reservado: quien lanza el trabajo
    /// a otro hilo lo reserva antes, para que el orden sea el de las peticiones.
    ///
    /// # Errors
    /// Los de [`text_status`](Self::text_status).
    pub fn text_status_with(
        &self,
        ticket: TextTicket,
        path: &Path,
        password: Option<String>,
    ) -> SpResult<TextStatus> {
        self.scan_text(ticket, path, password, &mut |_| {})
    }

    /// `after_page` se llama tras mirar cada página (las pruebas cancelan ahí).
    fn scan_text(
        &self,
        ticket: TextTicket,
        path: &Path,
        password: Option<String>,
        after_page: &mut dyn FnMut(usize),
    ) -> SpResult<TextStatus> {
        self.check_turn(ticket)?;
        let info = self.open(path, password)?;
        let result = self.scan_pages(ticket, &info, after_page);
        self.close(&info.doc_id);
        result
    }

    fn scan_pages(
        &self,
        ticket: TextTicket,
        info: &DocInfo,
        after_page: &mut dyn FnMut(usize),
    ) -> SpResult<TextStatus> {
        let protected = self.is_encrypted(&info.doc_id)?;
        let mut pages_without_text = Vec::new();
        for page in 0..info.page_count {
            self.check_turn(ticket)?;
            if self.page_needs_ocr(&info.doc_id, page)? {
                pages_without_text.push(page);
            }
            after_page(page);
        }
        Ok(TextStatus {
            page_count: info.page_count,
            pages_without_text,
            protected,
        })
    }
}

impl PdfInspector for PdfHandle {
    fn page_count(&self, path: &Path) -> SpResult<usize> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(Req::PageCount {
                path: path.to_path_buf(),
                reply,
            })
            .map_err(|_| gone())?;
        rx.recv().map_err(|_| gone())?
    }
}

struct Actor<'a> {
    service: &'a PdfService,
    docs: HashMap<String, PdfDoc<'a>>,
    cache: LruCache<(String, usize, u32), PngBytes>,
}

fn run(service: &PdfService, rx: &Receiver<Req>) {
    let Some(cap) = NonZeroUsize::new(CACHE_PAGES) else {
        return;
    };
    let mut actor = Actor {
        service,
        docs: HashMap::new(),
        cache: LruCache::new(cap),
    };
    // Termina cuando se sueltan todas las asas. Un pánico dentro de PDFium no mata el actor:
    // el llamante recibe `EngineFailed` porque su respuesta nunca llega.
    while let Ok(req) = rx.recv() {
        if catch_unwind(AssertUnwindSafe(|| actor.handle(req))).is_err() {
            tracing::error!("pánico dentro del actor de PDFium (petición descartada)");
        }
    }
}

impl<'a> Actor<'a> {
    fn handle(&mut self, req: Req) {
        match req {
            Req::Open {
                path,
                password,
                reply,
            } => {
                let _ = reply.send(self.open(&path, password.as_deref()));
            }
            Req::Close { doc_id } => {
                self.docs.remove(&doc_id);
                let stale: Vec<_> = self
                    .cache
                    .iter()
                    .filter(|(k, _)| k.0 == doc_id)
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in stale {
                    self.cache.pop(&k);
                }
            }
            Req::Render {
                doc_id,
                index,
                width,
                reply,
            } => {
                let _ = reply.send(self.render(&doc_id, index, width));
            }
            Req::PageCount { path, reply } => {
                let _ = reply.send(self.service.open(&path, None).map(|d| d.page_count()));
            }
            Req::PageNeedsOcr {
                doc_id,
                index,
                reply,
            } => {
                let _ = reply.send(self.page_needs_ocr(&doc_id, index));
            }
            Req::IsEncrypted { doc_id, reply } => {
                let _ = reply.send(self.doc(&doc_id).map(PdfDoc::is_encrypted));
            }
            Req::PageText {
                doc_id,
                index,
                reply,
            } => {
                let _ = reply.send(self.page_text(&doc_id, index));
            }
            Req::PageBlocks {
                doc_id,
                index,
                reply,
            } => {
                let _ = reply.send(
                    self.doc(&doc_id)
                        .and_then(|doc| doc.page_glyphs(index))
                        .map(|glyphs| editable_text(&glyphs)),
                );
            }
        }
    }

    fn doc(&self, doc_id: &str) -> SpResult<&PdfDoc<'a>> {
        self.docs
            .get(doc_id)
            .ok_or_else(|| SpError::with_detail(ErrorCode::Unsupported, "documento cerrado"))
    }

    fn page_text(&self, doc_id: &str, index: usize) -> SpResult<SelectableText> {
        // Solo los caracteres: este hilo también sirve los renders.
        Ok(selectable_text(&self.doc(doc_id)?.page_glyphs(index)?))
    }

    fn page_needs_ocr(&self, doc_id: &str, index: usize) -> SpResult<bool> {
        Ok(self.doc(doc_id)?.page_text_info(index)?.needs_ocr())
    }

    fn open(&mut self, path: &Path, password: Option<&str>) -> SpResult<DocInfo> {
        let doc = self.service.open(path, password)?;
        let page_count = doc.page_count();
        let pages = (0..page_count).map(|i| doc.page_size_pt(i)).collect();
        let doc_id = Uuid::new_v4().to_string();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.docs.insert(doc_id.clone(), doc);
        Ok(DocInfo {
            doc_id,
            name,
            page_count,
            pages,
        })
    }

    fn render(&mut self, doc_id: &str, index: usize, width: u32) -> Result<PngBytes, RenderError> {
        let doc = self.docs.get(doc_id).ok_or(RenderError::NotFound)?;
        if index >= doc.page_count() {
            return Err(RenderError::NotFound);
        }
        let key = (doc_id.to_owned(), index, width);
        if let Some(hit) = self.cache.get(&key) {
            return Ok(Arc::clone(hit));
        }
        let img = doc.render_page(index, width).map_err(RenderError::Failed)?;
        let mut png = Vec::new();
        PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Sub)
            .write_image(
                img.as_raw(),
                img.width(),
                img.height(),
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|e| {
                RenderError::Failed(SpError::with_detail(ErrorCode::EngineFailed, e.to_string()))
            })?;
        let png = Arc::new(png);
        self.cache.put(key, Arc::clone(&png));
        Ok(png)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn cancelling_mid_document_stops_asking_for_pages() {
        use sp_examples::Role;
        sp_examples::skip_unless!(Role::Spreadsheet);
        let pdf = PdfHandle::spawn(&repo().join("vendor/pdfium/bin")).unwrap();
        // Hace falta más de una página.
        let path = sp_examples::get(Role::Spreadsheet);
        assert!(pdf.page_count(&path).unwrap() > 1);
        let mut seen = Vec::new();
        let ticket = pdf.begin_text_status();
        let err = pdf
            .scan_text(ticket, &path, None, &mut |page| {
                seen.push(page);
                pdf.cancel_text_status();
            })
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Cancelled);
        assert_eq!(seen, [0], "tras cancelar no se pide ninguna página más");
    }

    /// Una página de 300 × 200 con «Hola» en Helvetica 20 con la base en (50, 100) del PDF.
    fn hola(
        crop: Option<[i64; 4]>,
        rotate: Option<i64>,
        content: &str,
    ) -> (tempfile::TempDir, PathBuf) {
        use lopdf::{Dictionary, Document, Object, Stream, dictionary};
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        });
        let stream = doc.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
        let ints = |v: [i64; 4]| Object::Array(v.iter().map(|n| Object::Integer(*n)).collect());
        let mut page = dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => ints([0, 0, 300, 200]),
            "Contents" => stream,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        };
        if let Some(crop) = crop {
            page.set("CropBox", ints(crop));
        }
        if let Some(rotate) = rotate {
            page.set("Rotate", rotate);
        }
        let page_id = doc.add_object(page);
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => vec![page_id.into()], "Count" => 1,
            }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hola.pdf");
        doc.save(&path).unwrap();
        (dir, path)
    }

    const HOLA: &str = "BT /F1 20 Tf 50 100 Td (Hola) Tj ET";

    /// La caja que ocupa todo el texto y el texto seguido.
    fn extent(text: &sp_reflow::SelectableText) -> (String, [f32; 4]) {
        let words: Vec<_> = text.lines.iter().flatten().collect();
        let said = words.iter().map(|w| w.text.as_str()).collect();
        let x0 = words.iter().map(|w| w.x).fold(f32::MAX, f32::min);
        let y0 = words.iter().map(|w| w.y).fold(f32::MAX, f32::min);
        let x1 = words.iter().map(|w| w.x + w.w).fold(f32::MIN, f32::max);
        let y1 = words.iter().map(|w| w.y + w.h).fold(f32::MIN, f32::max);
        (said, [x0, y0, x1, y1])
    }

    fn page_text_of(
        crop: Option<[i64; 4]>,
        rotate: Option<i64>,
        content: &str,
    ) -> sp_reflow::SelectableText {
        let pdf = PdfHandle::spawn(&repo().join("vendor/pdfium/bin")).unwrap();
        let (_dir, path) = hola(crop, rotate, content);
        let info = pdf.open(&path, None).unwrap();
        pdf.page_text(&info.doc_id, 0).unwrap()
    }

    fn near(a: f32, b: f32, tolerance: f32) -> bool {
        (a - b).abs() <= tolerance
    }

    #[test]
    fn page_text_returns_words_in_viewer_space() {
        let (said, [x0, y0, x1, y1]) = extent(&page_text_of(None, None, HOLA));
        assert_eq!(said, "Hola");
        // «Hola» en Helvetica 20 mide 41,1 de ancho; su base está a 200 − 100 de arriba.
        assert!(near(x0, 50.0, 2.0) && near(x1, 91.1, 2.0), "{x0} {x1}");
        assert!(
            y0 > 78.0 && y0 < 90.0 && y1 > 100.0 && y1 < 108.0,
            "{y0} {y1}"
        );
    }

    #[test]
    fn page_text_rotated_page() {
        // Girada 90°: la página se ve de 200 × 300 y el texto baja desde (100, 50).
        let (said, [x0, y0, x1, y1]) = extent(&page_text_of(None, Some(90), HOLA));
        assert_eq!(said, "Hola");
        assert!(near(y0, 50.0, 2.0) && near(y1, 91.1, 2.0), "{y0} {y1}");
        assert!(
            x0 > 90.0 && x1 < 125.0 && x0 < 100.5 && x1 > 99.5,
            "{x0} {x1}"
        );
    }

    #[test]
    fn page_text_rotated_page_keeps_lines_and_words() {
        let two = "BT /F1 20 Tf 50 150 Td (Uno dos) Tj 0 -30 Td (Tres cuatro) Tj ET";
        for rotate in [90, 180, 270] {
            let found = page_text_of(None, Some(rotate), two);
            let said: Vec<Vec<&str>> = found
                .lines
                .iter()
                .map(|l| l.iter().map(|w| w.text.as_str()).collect())
                .collect();
            assert_eq!(
                said,
                [vec!["Uno", "dos"], vec!["Tres", "cuatro"]],
                "giro {rotate}"
            );
        }
    }

    #[test]
    fn page_text_cropped_page() {
        // Recorte desplazado 20 a la derecha y 20 desde arriba (200 − 180).
        let (said, [x0, y0, _, y1]) = extent(&page_text_of(Some([20, 30, 280, 180]), None, HOLA));
        assert_eq!(said, "Hola");
        assert!(near(x0, 30.0, 2.0), "{x0}");
        assert!(
            y0 > 58.0 && y0 < 70.0 && y1 > 80.0 && y1 < 88.0,
            "{y0} {y1}"
        );
    }

    #[test]
    fn page_blocks_gives_the_paragraph_where_the_viewer_shows_it() {
        let pdf = PdfHandle::spawn(&repo().join("vendor/pdfium/bin")).unwrap();
        let (_dir, path) = hola(None, None, HOLA);
        let info = pdf.open(&path, None).unwrap();
        let found = pdf.page_blocks(&info.doc_id, 0).unwrap();
        let (said, [x0, y0, x1, y1]) = extent(&pdf.page_text(&info.doc_id, 0).unwrap());
        assert_eq!(found.blocks.len(), 1);
        let block = &found.blocks[0];
        assert_eq!(block.text, said);
        assert!(near(block.x, x0, 1.0) && near(block.x + block.w, x1, 1.0));
        assert!(near(block.y, y0, 1.0) && near(block.y + block.h, y1, 1.0));
        assert_eq!(block.family, "sans");
        assert_eq!(
            pdf.page_blocks("no-existe", 0).unwrap_err().code,
            ErrorCode::Unsupported
        );
    }

    #[test]
    fn page_text_page_without_text_is_empty() {
        let found = page_text_of(None, None, "0 0 300 200 re f");
        assert!(found.lines.is_empty());
        assert!(!found.truncated);
    }

    #[test]
    fn page_text_unknown_doc_or_page() {
        let pdf = PdfHandle::spawn(&repo().join("vendor/pdfium/bin")).unwrap();
        assert_eq!(
            pdf.page_text("no-existe", 0).unwrap_err().code,
            ErrorCode::Unsupported
        );
        let (_dir, path) = hola(None, None, HOLA);
        let info = pdf.open(&path, None).unwrap();
        assert_eq!(
            pdf.page_text(&info.doc_id, 1).unwrap_err().code,
            ErrorCode::Unsupported
        );
    }
}
