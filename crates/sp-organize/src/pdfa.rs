//! La marca PDF/A de un documento (`pdfaid:*` en el XMP del catálogo): saber si la tiene y
//! quitarla de una copia que ya no cumple PDF/A.
//!
//! Una herramienta que cambia un PDF/A (Organizar, Recortar, Numerar…) no comprueba PDF/A: su
//! copia deja de cumplirlo, pero conservaría el XMP que dice que lo cumple. Así que, si el original
//! lo declaraba, la copia se entrega sin `pdfaid:*` (el resto del XMP queda igual y sigue siendo
//! XML válido) y con el aviso [`NO_LONGER_PDFA`].
//!
//! Comprobado con qpdf 12.4.2: `--json-stream-data=file` escribe los datos ya decodificados del
//! flujo y `--update-from-json` con `datafile` los sustituye (con un `/Length` nuevo) conservando
//! el cifrado de la copia.

use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::Path;

use serde_json::{Map, Value, json};
use sp_core::{JobCtx, SpResult};

use crate::Qpdf;
use crate::exec::path_text;
use crate::qpdf::BAD_JSON;

/// Aviso de una copia de un PDF/A hecha por cualquier herramienta que no sea «PDF a PDF/A» ni la
/// firma digital.
pub const NO_LONGER_PDFA: &str = "El original era PDF/A, pero la copia ya no lo cumple y no lo declara. Si la necesitas en PDF/A, pásala otra vez por «PDF a PDF/A».";

const NS_PDFAID: &str = "http://www.aiim.org/pdfa/ns/id/";
/// Tamaño máximo del XMP que se lee.
const MAX_XMP: u64 = 16 * 1024 * 1024;

/// Dónde empieza y acaba, en `text`, el XML del paquete XMP.
fn packet(text: &str) -> Option<(usize, usize)> {
    let start = text.find("<x:xmpmeta").or_else(|| text.find("<rdf:RDF"))?;
    let end_tag = if text[start..].starts_with("<x:xmpmeta") {
        "</x:xmpmeta>"
    } else {
        "</rdf:RDF>"
    };
    let end = text.rfind(end_tag)? + end_tag.len();
    (end > start).then_some((start, end))
}

/// La parte de PDF/A que declara el XMP (`pdfaid:part`, como elemento o atributo).
#[must_use]
pub fn declared_part(xmp: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(xmp).ok()?;
    let (start, end) = packet(text)?;
    let doc = roxmltree::Document::parse(&text[start..end]).ok()?;
    doc.descendants().find_map(|n| {
        if n.tag_name().namespace() == Some(NS_PDFAID) && n.tag_name().name() == "part" {
            return Some(n.text().unwrap_or_default().trim().to_owned());
        }
        n.attributes()
            .find(|a| a.namespace() == Some(NS_PDFAID) && a.name() == "part")
            .map(|a| a.value().trim().to_owned())
    })
}

/// El XMP sin ninguna propiedad `pdfaid:*` (elementos y atributos); lo demás, byte a byte.
/// `None` si no tiene ninguna o no se puede leer.
#[must_use]
pub fn without_claim(xmp: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(xmp).ok()?;
    let (start, end) = packet(text)?;
    let inner = &text[start..end];
    let doc = roxmltree::Document::parse(inner).ok()?;
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    for node in doc.descendants().filter(roxmltree::Node::is_element) {
        if node.tag_name().namespace() == Some(NS_PDFAID) {
            let r = node.range();
            cuts.push((r.start, r.end));
            continue;
        }
        for attr in node.attributes() {
            if attr.namespace() == Some(NS_PDFAID) {
                let r = attr.range();
                // Con el espacio que lo separa del anterior.
                let before = inner[..r.start].trim_end_matches([' ', '\t', '\r', '\n']);
                cuts.push((before.len(), r.end));
            }
        }
    }
    if cuts.is_empty() {
        return None;
    }
    cuts.sort_unstable();
    let mut kept = String::with_capacity(text.len());
    kept.push_str(&text[..start]);
    let mut at = 0;
    for (from, to) in cuts {
        // Lo que va dentro de algo ya quitado.
        if from < at {
            continue;
        }
        kept.push_str(&inner[at..from]);
        at = to;
    }
    kept.push_str(&inner[at..]);
    kept.push_str(&text[end..]);
    // Tiene que seguir siendo XML.
    let (s, e) = packet(&kept)?;
    roxmltree::Document::parse(&kept[s..e]).ok()?;
    Some(kept.into_bytes())
}

/// El flujo de metadatos del catálogo.
struct Metadata {
    /// Cabecera del informe, para `--update-from-json`.
    header: Value,
    /// `«12 0 R»`.
    reference: String,
    dict: Map<String, Value>,
    data: Vec<u8>,
}

/// `qpdf --json=2 --json-key=qpdf` de `path` con `extra`; `None` si no se puede leer.
fn report(
    qpdf: &Qpdf,
    (path, password): (&str, Option<&str>),
    extra: &[String],
    work: &Path,
    ctx: &JobCtx,
) -> SpResult<Option<(Value, bool)>> {
    let json = work.join("marca-pdfa.json");
    let mut args: Vec<String> = password
        .map(|p| format!("--password={p}"))
        .into_iter()
        .collect();
    args.extend(["--json=2".to_owned(), "--json-key=qpdf".to_owned()]);
    args.extend_from_slice(extra);
    args.push(path.to_owned());
    args.push(path_text(&json)?.to_owned());
    let found = match qpdf.run(&args, ctx) {
        Ok(run) => match serde_json::from_reader::<_, Value>(BufReader::new(File::open(&json)?)) {
            Ok(value) => Ok(Some((value, run.warnings))),
            Err(_) => Ok(None),
        },
        Err(e) if e.detail.as_deref() == Some(BAD_JSON) => Ok(None),
        Err(e) => Err(e),
    };
    // Lleva contenido del documento; si no se puede borrar, se va con el temporal.
    let _ = fs::remove_file(&json);
    found
}

/// `«12 0 R»` → `12,0`, como lo pide `--json-object`.
fn selector(reference: &str) -> Option<String> {
    let (number, generation) = reference.strip_suffix(" R")?.split_once(' ')?;
    (number.bytes().all(|b| b.is_ascii_digit()) && generation.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("{number},{generation}"))
}

/// El XMP del catálogo de `path`; `None` si no tiene o no se puede leer. El segundo valor dice si
/// qpdf avisó de algo.
fn metadata(
    qpdf: &Qpdf,
    file: (&str, Option<&str>),
    work: &Path,
    ctx: &JobCtx,
) -> SpResult<(Option<Metadata>, bool)> {
    let mut warned = false;
    let mut object = |selector: &str, extra: &[&str]| -> SpResult<Option<(Value, Value)>> {
        let mut args = vec![format!("--json-object={selector}")];
        args.extend(extra.iter().map(|&a| a.to_owned()));
        let Some((mut found, w)) = report(qpdf, file, &args, work, ctx)? else {
            return Ok(None);
        };
        warned |= w;
        let header = found["qpdf"][0].take();
        let objects = found["qpdf"][1].take();
        Ok(Some((header, objects)))
    };
    let Some((_, trailer)) = object("trailer", &[])? else {
        return Ok((None, warned));
    };
    let Some(root) = trailer["trailer"]["value"]["/Root"]
        .as_str()
        .and_then(selector)
    else {
        return Ok((None, warned));
    };
    let Some((_, catalog)) = object(&root, &[])? else {
        return Ok((None, warned));
    };
    let reference = catalog
        .as_object()
        .and_then(|o| o.values().next())
        .and_then(|c| c["value"]["/Metadata"].as_str())
        .map(str::to_owned);
    let Some((reference, wanted)) = reference.and_then(|r| selector(&r).map(|s| (r, s))) else {
        return Ok((None, warned));
    };
    let prefix = work.join("xmp");
    let prefix_arg = format!("--json-stream-prefix={}", path_text(&prefix)?);
    let found = object(&wanted, &["--json-stream-data=file", &prefix_arg])?;
    let Some((header, mut objects)) = found else {
        return Ok((None, warned));
    };
    let mut stream = objects[format!("obj:{reference}")]["stream"].take();
    let data = match stream["datafile"].as_str() {
        Some(file) => {
            let path = Path::new(file);
            let mut data = Vec::new();
            let read = File::open(path).and_then(|f| f.take(MAX_XMP + 1).read_to_end(&mut data));
            let _ = fs::remove_file(path);
            read?;
            data
        }
        None => return Ok((None, warned)),
    };
    if data.len() as u64 > MAX_XMP {
        return Ok((None, warned));
    }
    let Value::Object(dict) = stream["dict"].take() else {
        return Ok((None, warned));
    };
    Ok((
        Some(Metadata {
            header,
            reference,
            dict,
            data,
        }),
        warned,
    ))
}

/// La parte de PDF/A que declara `path` (ruta absoluta) en su XMP, si declara alguna. Lo que no se
/// puede leer cuenta como que no la declara. `work` es una carpeta temporal propia.
///
/// # Errors
/// Los de [`Qpdf::run`] (salvo un informe ilegible) e `Io`.
pub fn pdfa_part(
    qpdf: &Qpdf,
    path: &str,
    password: Option<&str>,
    work: &Path,
    ctx: &JobCtx,
) -> SpResult<Option<String>> {
    let (found, _) = metadata(qpdf, (path, password), work, ctx)?;
    Ok(found.and_then(|m| declared_part(&m.data)))
}

/// Escribe en `to` una copia de `from` (ruta absoluta; con su cifrado, si lo tiene) sin la marca
/// PDF/A. `None` si `from` no la tiene (y entonces no se escribe nada); si no, si qpdf avisó.
///
/// # Errors
/// Los de [`Qpdf::run`] e `Io`.
pub fn strip_pdfa_claim(
    qpdf: &Qpdf,
    from: &str,
    password: Option<&str>,
    to: &Path,
    work: &Path,
    ctx: &JobCtx,
) -> SpResult<Option<bool>> {
    let (found, mut warned) = metadata(qpdf, (from, password), work, ctx)?;
    let Some(mut meta) = found else {
        return Ok(None);
    };
    let Some(data) = without_claim(&meta.data) else {
        return Ok(None);
    };
    meta.data.clear();
    // Los datos nuevos van sin comprimir.
    for key in ["/Filter", "/DecodeParms", "/Length", "/DL"] {
        meta.dict.remove(key);
    }
    let datafile = work.join("xmp-sin-pdfa.xml");
    let changes = work.join("sin-pdfa.json");
    fs::write(&datafile, &data)?;
    let update = json!({ "qpdf": [meta.header, {
        format!("obj:{}", meta.reference): { "stream": {
            "dict": meta.dict, "datafile": path_text(&datafile)?,
        } },
    }] });
    let written = serde_json::to_vec(&update)
        .map_err(|e| sp_core::SpError::with_detail(sp_core::ErrorCode::EngineFailed, e.to_string()))
        .and_then(|bytes| Ok(fs::write(&changes, bytes)?));
    let result = written.and_then(|()| {
        let mut args: Vec<String> = password
            .map(|p| format!("--password={p}"))
            .into_iter()
            .collect();
        args.push(from.to_owned());
        args.push(format!("--update-from-json={}", path_text(&changes)?));
        args.push(path_text(to)?.to_owned());
        qpdf.run(&args, ctx)
    });
    // Llevan contenido del documento; si no se pueden borrar, se van con el temporal.
    let _ = fs::remove_file(&datafile);
    let _ = fs::remove_file(&changes);
    warned |= result?.warnings;
    Ok(Some(warned))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const ELEMENTS: &str = "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\n   <pdfaid:part>2</pdfaid:part>\n   <pdfaid:conformance>B</pdfaid:conformance>\n  </rdf:Description>\n  <rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n   <dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">Informe &amp; anexo</rdf:li></rdf:Alt></dc:title>\n  </rdf:Description>\n </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>";

    const ATTRIBUTES: &str = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:a=\"http://www.aiim.org/pdfa/ns/id/\" xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\" a:part=\"1\" a:conformance=\"B\" pdf:Producer=\"Seraphin\"/></rdf:RDF></x:xmpmeta>";

    #[test]
    fn reads_the_declared_part() {
        assert_eq!(declared_part(ELEMENTS.as_bytes()).as_deref(), Some("2"));
        assert_eq!(declared_part(ATTRIBUTES.as_bytes()).as_deref(), Some("1"));
        assert_eq!(
            declared_part(b"<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"/>"),
            None
        );
        assert_eq!(declared_part(b"\xff\xfe no es texto"), None);
    }

    #[test]
    fn removes_only_the_claim_and_keeps_valid_xml() {
        let stripped = String::from_utf8(without_claim(ELEMENTS.as_bytes()).unwrap()).unwrap();
        assert!(!stripped.contains("pdfaid:part"), "{stripped}");
        assert!(!stripped.contains("pdfaid:conformance"), "{stripped}");
        assert!(stripped.contains("Informe &amp; anexo"), "{stripped}");
        assert!(stripped.starts_with("<?xpacket begin="), "{stripped}");
        assert!(stripped.ends_with("<?xpacket end=\"w\"?>"), "{stripped}");
        assert_eq!(declared_part(stripped.as_bytes()), None);

        let stripped = String::from_utf8(without_claim(ATTRIBUTES.as_bytes()).unwrap()).unwrap();
        assert!(!stripped.contains("a:part"), "{stripped}");
        assert!(!stripped.contains("a:conformance"), "{stripped}");
        assert!(stripped.contains("pdf:Producer=\"Seraphin\""), "{stripped}");
        let (s, e) = packet(&stripped).unwrap();
        roxmltree::Document::parse(&stripped[s..e]).unwrap();
    }

    #[test]
    fn nothing_to_remove_is_none() {
        let plain = ELEMENTS
            .replace("<pdfaid:part>2</pdfaid:part>", "")
            .replace("<pdfaid:conformance>B</pdfaid:conformance>", "");
        assert_eq!(without_claim(plain.as_bytes()), None);
        assert_eq!(without_claim(b"<x:xmpmeta roto"), None);
    }

    #[test]
    fn selectors_come_from_references() {
        assert_eq!(selector("12 0 R").as_deref(), Some("12,0"));
        assert_eq!(selector("12 0"), None);
        assert_eq!(selector("--x 0 R"), None);
    }
}
