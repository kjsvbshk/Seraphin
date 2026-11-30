//! PDF → imágenes: páginas renderizadas e imágenes incrustadas.

use crate::PdfDoc;
use crate::create::engine_err;
use image::DynamicImage;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use pdfium_render::prelude::PdfPageObjectsCommon;
use sp_core::{SpError, SpResult};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

/// Calidad JPEG al escribir imágenes desde un PDF.
const JPEG_QUALITY: u8 = 90;

/// Formato de imagen de salida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpg,
}

/// RGB sobre fondo blanco (JPEG no tiene alfa).
fn on_white(img: &DynamicImage) -> image::RgbImage {
    let rgba = img.to_rgba8();
    image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let mix = |c: u8| ((u16::from(c) * u16::from(a) + 255 * (255 - u16::from(a))) / 255) as u8;
        image::Rgb([mix(r), mix(g), mix(b)])
    })
}

impl ImageFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpg => "jpg",
        }
    }

    /// Codifica `img` en `out`.
    fn write(&self, img: &DynamicImage, out: &mut dyn Write) -> SpResult<()> {
        let mut w = BufWriter::new(out);
        match self {
            ImageFormat::Png => img.write_with_encoder(PngEncoder::new(&mut w)),
            ImageFormat::Jpg => JpegEncoder::new_with_quality(&mut w, JPEG_QUALITY)
                .encode_image(&DynamicImage::ImageRgb8(on_white(img))),
        }
        .map_err(engine_err)?;
        w.flush().map_err(SpError::from)
    }

    /// Escribe `img` en `path` sin sobrescribir (falla si ya existe; si la codificación falla
    /// borra solo el archivo que acaba de crear).
    fn save(&self, img: &DynamicImage, path: &Path) -> SpResult<()> {
        let mut file = File::create_new(path)?;
        let res = self.write(img, &mut file);
        if res.is_err() {
            drop(file);
            let _ = std::fs::remove_file(path);
        }
        res
    }
}

impl PdfDoc<'_> {
    /// Renderiza la página `index` a `width_px` de ancho y la codifica en `out` (p. ej. el
    /// manejador de `sp_core::create_output`). Quien llama borra el archivo si esto falla.
    pub fn render_page_to_writer(
        &self,
        index: usize,
        width_px: u32,
        out: &mut dyn Write,
        format: ImageFormat,
    ) -> SpResult<()> {
        let img = DynamicImage::ImageRgba8(self.render_page(index, width_px)?);
        format.write(&img, out)
    }

    /// Renderiza la página `index` a `width_px` de ancho y la guarda en `path` (no sobrescribe).
    pub fn render_page_to_file(
        &self,
        index: usize,
        width_px: u32,
        path: &Path,
        format: ImageFormat,
    ) -> SpResult<()> {
        let img = DynamicImage::ImageRgba8(self.render_page(index, width_px)?);
        format.save(&img, path)
    }

    /// Extrae las imágenes incrustadas a `out_dir` como `imagen-<n>.<ext>` (n desde 1).
    pub fn extract_images(&self, out_dir: &Path, format: ImageFormat) -> SpResult<Vec<PathBuf>> {
        self.extract_images_with(out_dir, format, &|_, _| Ok(()))
    }

    /// Como [`extract_images`](Self::extract_images); `step(página, total)` se llama antes de cada
    /// página y puede abortar devolviendo `Err`. Si falla, borra lo ya escrito.
    pub fn extract_images_with(
        &self,
        out_dir: &Path,
        format: ImageFormat,
        step: &dyn Fn(usize, usize) -> SpResult<()>,
    ) -> SpResult<Vec<PathBuf>> {
        let mut written: Vec<PathBuf> = Vec::new();
        let res = self.extract_into(out_dir, format, step, &mut written);
        if res.is_err() {
            for p in &written {
                let _ = std::fs::remove_file(p);
            }
            written.clear();
        }
        res.map(|()| written)
    }

    fn extract_into(
        &self,
        out_dir: &Path,
        format: ImageFormat,
        step: &dyn Fn(usize, usize) -> SpResult<()>,
        written: &mut Vec<PathBuf>,
    ) -> SpResult<()> {
        let total = self.page_count();
        for i in 0..total {
            step(i, total)?;
            let page = self.page(i)?;
            self.collect_images(page.objects(), 0, out_dir, format, written)?;
        }
        if written.is_empty() {
            // Imágenes que no son objetos de página (p. ej. rellenos con patrón de PowerPoint).
            self.scan_image_xobjects(out_dir, format, step, written)?;
        }
        step(total, total)
    }
}

/// Profundidad máxima al entrar en formularios XObject anidados.
const MAX_FORM_DEPTH: usize = 8;

impl PdfDoc<'_> {
    /// Guarda las imágenes de `objects`, entrando en los formularios XObject (PowerPoint, etc.).
    fn collect_images<'a, C: PdfPageObjectsCommon<'a>>(
        &self,
        objects: &C,
        depth: usize,
        out_dir: &Path,
        format: ImageFormat,
        written: &mut Vec<PathBuf>,
    ) -> SpResult<()> {
        for idx in 0..objects.len() {
            let Ok(obj) = objects.get(idx) else { continue };
            if let Some(form) = obj.as_x_object_form_object() {
                if depth < MAX_FORM_DEPTH {
                    self.collect_images(form, depth + 1, out_dir, format, written)?;
                }
                continue;
            }
            let Some(image_obj) = obj.as_image_object() else {
                continue;
            };
            let img = image_obj
                .get_processed_image(&self.doc)
                .or_else(|_| image_obj.get_raw_image());
            // Imágenes que PDFium no sabe decodificar se omiten.
            let Ok(img) = img else { continue };
            let path = out_dir.join(format!(
                "imagen-{}.{}",
                written.len() + 1,
                format.extension()
            ));
            format.save(&img, &path)?;
            written.push(path);
        }
        Ok(())
    }
}

/// Número de componentes de un espacio de color simple (gris o RGB); `None` si no se soporta.
fn components(pdf: &lopdf::Document, cs: &lopdf::Object) -> Option<usize> {
    let (_, cs) = pdf.dereference(cs).ok()?;
    match cs {
        lopdf::Object::Name(n) => match n.as_slice() {
            b"DeviceGray" | b"CalGray" => Some(1),
            b"DeviceRGB" | b"CalRGB" => Some(3),
            _ => None,
        },
        lopdf::Object::Array(items) if items.first()?.as_name().ok()? == b"ICCBased" => {
            let (_, icc) = pdf.dereference(items.get(1)?).ok()?;
            match icc.as_stream().ok()?.dict.get(b"N").ok()?.as_i64().ok()? {
                1 => Some(1),
                3 => Some(3),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Imagen de un XObject (JPEG, o 8 bits gris/RGB); `bool` indica que el contenido ya es JPEG.
fn decode_xobject(pdf: &lopdf::Document, s: &lopdf::Stream) -> Option<(DynamicImage, bool)> {
    let filters = s.filters().unwrap_or_default();
    if filters.last().copied() == Some(b"DCTDecode".as_slice()) && filters.len() == 1 {
        let img = image::load_from_memory_with_format(&s.content, image::ImageFormat::Jpeg).ok()?;
        return Some((img, true));
    }
    let w = u32::try_from(s.dict.get(b"Width").ok()?.as_i64().ok()?).ok()?;
    let h = u32::try_from(s.dict.get(b"Height").ok()?.as_i64().ok()?).ok()?;
    if s.dict.get(b"BitsPerComponent").ok()?.as_i64().ok()? != 8 {
        return None;
    }
    let n = components(pdf, s.dict.get(b"ColorSpace").ok()?)?;
    let data = s.decompressed_content().ok()?;
    if data.len() != (w as usize).checked_mul(h as usize)?.checked_mul(n)? {
        return None;
    }
    let img = match n {
        1 => image::GrayImage::from_raw(w, h, data).map(DynamicImage::ImageLuma8)?,
        _ => image::RgbImage::from_raw(w, h, data).map(DynamicImage::ImageRgb8)?,
    };
    Some((img, false))
}

/// Entra en un diccionario de recursos y anota las imágenes (ids únicos, en orden de aparición).
fn walk_resources(
    pdf: &lopdf::Document,
    res: &lopdf::Dictionary,
    depth: usize,
    seen: &mut std::collections::HashSet<lopdf::ObjectId>,
    images: &mut Vec<lopdf::ObjectId>,
) {
    use lopdf::Object;
    if depth > MAX_FORM_DEPTH {
        return;
    }
    let dict_of = |o: &Object| -> Option<lopdf::Dictionary> {
        match pdf.dereference(o).ok()?.1 {
            Object::Dictionary(d) => Some(d.clone()),
            _ => None,
        }
    };
    if let Some(xobjects) = res.get(b"XObject").ok().and_then(dict_of) {
        for (_, v) in xobjects.iter() {
            let Ok(id) = v.as_reference() else { continue };
            if !seen.insert(id) {
                continue;
            }
            let Some(Ok(s)) = pdf.objects.get(&id).map(Object::as_stream) else {
                continue;
            };
            match s.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) {
                Some(b"Image") => images.push(id),
                Some(b"Form") => {
                    if let Some(r) = s.dict.get(b"Resources").ok().and_then(dict_of) {
                        walk_resources(pdf, &r, depth + 1, seen, images);
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(patterns) = res.get(b"Pattern").ok().and_then(dict_of) {
        for (_, v) in patterns.iter() {
            if let Ok(id) = v.as_reference()
                && !seen.insert(id)
            {
                continue;
            }
            let Ok((_, obj)) = pdf.dereference(v) else {
                continue;
            };
            let pdict = match obj {
                Object::Stream(s) => Some(&s.dict),
                Object::Dictionary(d) => Some(d),
                _ => None,
            };
            if let Some(r) = pdict
                .and_then(|d| d.get(b"Resources").ok())
                .and_then(dict_of)
            {
                walk_resources(pdf, &r, depth + 1, seen, images);
            }
        }
    }
}

impl PdfDoc<'_> {
    /// Imágenes referenciadas por los recursos de las páginas (XObject, formularios y patrones),
    /// sin duplicados y sin máscaras. Solo se usa si el recorrido de objetos de página no halló
    /// nada: PowerPoint, por ejemplo, rellena trazados con patrones que contienen la imagen.
    /// Las imágenes huérfanas del archivo no se extraen.
    fn scan_image_xobjects(
        &self,
        out_dir: &Path,
        format: ImageFormat,
        step: &dyn Fn(usize, usize) -> SpResult<()>,
        written: &mut Vec<PathBuf>,
    ) -> SpResult<()> {
        let bytes = self.doc.save_to_bytes().map_err(engine_err)?;
        let pdf = lopdf::Document::load_mem(&bytes).map_err(engine_err)?;
        let mut seen = std::collections::HashSet::new();
        let mut ids = Vec::new();
        for page_id in pdf.get_pages().into_values() {
            let (own, inherited) = pdf.get_page_resources(page_id).map_err(engine_err)?;
            let mut dicts: Vec<lopdf::Dictionary> = own.into_iter().cloned().collect();
            for rid in inherited {
                if let Ok(d) = pdf.get_dictionary(rid) {
                    dicts.push(d.clone());
                }
            }
            for d in &dicts {
                walk_resources(&pdf, d, 0, &mut seen, &mut ids);
            }
        }
        let mut masks = std::collections::HashSet::new();
        for id in &ids {
            if let Some(Ok(s)) = pdf.objects.get(id).map(lopdf::Object::as_stream) {
                for key in [b"SMask".as_slice(), b"Mask"] {
                    if let Ok(m) = s.dict.get(key).and_then(lopdf::Object::as_reference) {
                        masks.insert(m);
                    }
                }
            }
        }
        ids.retain(|id| !masks.contains(id));
        let total = ids.len();
        for (n, id) in ids.iter().enumerate() {
            step(n, total)?;
            let Some(Ok(s)) = pdf.objects.get(id).map(lopdf::Object::as_stream) else {
                continue;
            };
            let Some((img, is_jpeg)) = decode_xobject(&pdf, s) else {
                continue;
            };
            let path = out_dir.join(format!(
                "imagen-{}.{}",
                written.len() + 1,
                format.extension()
            ));
            if is_jpeg && format == ImageFormat::Jpg {
                // El JPEG original se copia tal cual, sin recomprimir. `create_new`: nunca
                // sobrescribe un archivo existente (igual que `ImageFormat::save`).
                let mut file = File::create_new(&path)?;
                if let Err(e) = file.write_all(&s.content) {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(e.into());
                }
            } else {
                format.save(&img, &path)?;
            }
            written.push(path);
        }
        Ok(())
    }
}
