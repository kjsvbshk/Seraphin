//! Copia de un OOXML (`.docx`, `.xlsx`, `.pptx`) para Microsoft Office sin referencias externas
//! que Office podría seguir al abrirlo: imágenes vinculadas, plantilla adjunta
//! (`attachedTemplate`), objetos OLE, marcos, subdocumentos, vínculos a otros libros…
//!
//! No se borran las relaciones (las partes las citan por `r:id` y Office podría dar el archivo
//! por dañado): se cambia su destino por un nombre relativo inexistente, que Office busca, como
//! mucho, junto a la copia temporal. Los hipervínculos se conservan: no se siguen al abrir y el
//! PDF debe mantenerlos.

use sp_core::{ErrorCode, SpError, SpResult};
use std::io::{Read, Write};
use std::ops::Range;
use std::path::Path;

/// Destino que sustituye a los externos: relativo y sin esquema, así que nunca es de red.
const BLOCKED_TARGET: &str = "seraphin-bloqueado";
/// Tope de lectura de un `.rels` (los reales ocupan pocos KiB).
const MAX_RELS: u64 = 16 << 20;

fn corrupt() -> SpError {
    SpError::with_detail(
        ErrorCode::CorruptPdf,
        "el archivo no es un documento válido",
    )
}

/// ¿Hay que neutralizar esta relación? Toda externa salvo los hipervínculos.
fn is_remote(rel_type: &str, external: bool) -> bool {
    external && rel_type.rsplit('/').next() != Some("hyperlink")
}

/// Reescribe un `.rels`; devuelve el XML nuevo y cuántos destinos cambió.
fn rewrite_rels(xml: &str) -> SpResult<(String, usize)> {
    let doc = roxmltree::Document::parse(xml).map_err(|_| corrupt())?;
    let mut edits: Vec<Range<usize>> = doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "Relationship")
        .filter(|n| {
            let external = n
                .attribute("TargetMode")
                .is_some_and(|m| m.eq_ignore_ascii_case("External"));
            is_remote(n.attribute("Type").unwrap_or_default(), external)
        })
        .filter_map(|n| {
            n.attributes()
                .find(|a| a.name() == "Target" && a.namespace().is_none())
                .map(|a| a.range_value())
        })
        .collect();
    let count = edits.len();
    edits.sort_by_key(|r| std::cmp::Reverse(r.start));
    let mut out = xml.to_owned();
    for r in edits {
        out.replace_range(r, BLOCKED_TARGET);
    }
    Ok((out, count))
}

/// Copia `src` en `dst` (que no debe existir) neutralizando las relaciones externas de todos
/// los `.rels`. El resto de partes se copian tal cual, sin recomprimir. Devuelve cuántas
/// relaciones cambió. Un ZIP o un `.rels` ilegible es un documento dañado.
pub(crate) fn copy_without_remote_refs(src: &Path, dst: &Path) -> SpResult<usize> {
    let mut zin = zip::ZipArchive::new(std::fs::File::open(src)?).map_err(|_| corrupt())?;
    let mut zout = zip::ZipWriter::new(
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dst)?,
    );
    let zerr = |e: zip::result::ZipError| SpError::with_detail(ErrorCode::Io, e.to_string());
    let mut changed = 0;
    for i in 0..zin.len() {
        let entry = zin.by_index_raw(i).map_err(|_| corrupt())?;
        let is_rels = String::from_utf8_lossy(entry.name_raw())
            .to_ascii_lowercase()
            .ends_with(".rels");
        if !is_rels {
            zout.raw_copy_file(entry).map_err(zerr)?;
            continue;
        }
        drop(entry);
        let mut entry = zin.by_index(i).map_err(|_| corrupt())?;
        let name = entry.name().map_or_else(
            |_| String::from_utf8_lossy(entry.name_raw()).into_owned(),
            |n| n.into_owned(),
        );
        let mut xml = String::new();
        entry
            .by_ref()
            .take(MAX_RELS + 1)
            .read_to_string(&mut xml)
            .map_err(|_| corrupt())?;
        if xml.len() as u64 > MAX_RELS {
            return Err(corrupt());
        }
        let (xml, n) = rewrite_rels(&xml)?;
        changed += n;
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zout.start_file(name, opts).map_err(zerr)?;
        zout.write_all(xml.as_bytes())?;
    }
    zout.finish().map_err(zerr)?;
    Ok(changed)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/attachedTemplate" Target="http://ejemplo.invalid/plantilla.dotm" TargetMode="External"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target='\\host@80\x.png' TargetMode='External'/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://seraphin.invalid/" TargetMode="External"/><Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/><Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="http://a.invalid/&amp;b.png" TargetMode="External"/></Relationships>"#;

    #[test]
    fn external_targets_are_neutralized_but_hyperlinks_and_parts_are_kept() {
        let (out, n) = rewrite_rels(RELS).unwrap();
        assert_eq!(n, 3);
        assert!(!out.contains("ejemplo.invalid"));
        assert!(!out.contains("host@80"));
        assert!(!out.contains("a.invalid"));
        assert!(
            out.contains("https://seraphin.invalid/"),
            "hipervínculo intacto"
        );
        assert!(
            out.contains(r#"Target="media/image1.png""#),
            "parte interna intacta"
        );
        assert_eq!(out.matches(BLOCKED_TARGET).count(), 3);
        // Sigue siendo XML válido y con los mismos Id.
        let doc = roxmltree::Document::parse(&out).unwrap();
        let ids: Vec<_> = doc
            .descendants()
            .filter_map(|n| n.attribute("Id"))
            .collect();
        assert_eq!(ids, ["rId1", "rId2", "rId3", "rId4", "rId5"]);
    }

    #[test]
    fn copy_rewrites_every_rels_part_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.docx");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&src).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("word/document.xml", o).unwrap();
            z.write_all(b"<w:document/>").unwrap();
            z.start_file("word/_rels/settings.xml.rels", o).unwrap();
            z.write_all(RELS.as_bytes()).unwrap();
            z.start_file("_rels/.rels", o).unwrap();
            z.write_all(br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#).unwrap();
            z.finish().unwrap();
        }
        let dst = dir.path().join("b.docx");
        assert_eq!(copy_without_remote_refs(&src, &dst).unwrap(), 3);
        let mut z = zip::ZipArchive::new(std::fs::File::open(&dst).unwrap()).unwrap();
        let read = |z: &mut zip::ZipArchive<std::fs::File>, name: &str| {
            let mut s = String::new();
            z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
            s
        };
        assert_eq!(read(&mut z, "word/document.xml"), "<w:document/>");
        assert!(!read(&mut z, "word/_rels/settings.xml.rels").contains("ejemplo.invalid"));
        assert!(read(&mut z, "_rels/.rels").contains("word/document.xml"));
        // Nunca sobrescribe.
        assert!(copy_without_remote_refs(&src, &dst).is_err());
    }

    #[test]
    fn broken_input_is_reported_as_damaged() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.docx");
        std::fs::write(&src, b"no soy un zip").unwrap();
        let err = copy_without_remote_refs(&src, &dir.path().join("b.docx")).unwrap_err();
        assert_eq!(err.code, ErrorCode::CorruptPdf);
    }
}
