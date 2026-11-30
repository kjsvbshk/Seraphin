#![allow(clippy::unwrap_used)]

//! «100 % local»: convertir un documento que referencia contenido remoto no debe abrir ninguna
//! conexión de red. Se usa un servidor local (127.0.0.1, puerto aleatorio) como cebo y se cuentan
//! las conexiones aceptadas.

use sp_convert::{ConversionEngine, ConvertRequest, Format};
use sp_core::{CancelToken, ErrorCode, JobCtx, OutputTarget};
use sp_office::{LibreOfficeEngine, locate_soffice, run_soffice, write_profile};
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

/// Servidor cebo: cuenta las conexiones entrantes.
struct Bait {
    port: u16,
    hits: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Bait {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (h, s) = (Arc::clone(&hits), Arc::clone(&stop));
        let thread = std::thread::spawn(move || {
            while !s.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        h.fetch_add(1, Ordering::SeqCst);
                        // Respuesta inmediata: el cliente (p. ej. WebDAV) no se queda esperando.
                        let _ = stream.write_all(
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Self {
            port,
            hits,
            stop,
            thread: Some(thread),
        }
    }

    fn origin(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/x.css", self.port)
    }

    fn finish(mut self) -> usize {
        // Margen para conexiones en vuelo.
        std::thread::sleep(Duration::from_millis(300));
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            t.join().unwrap();
        }
        self.hits.load(Ordering::SeqCst)
    }
}

fn zip_file(path: &Path, files: &[(&str, &str)]) {
    let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    for (name, body) in files {
        z.start_file(*name, opts).unwrap();
        z.write_all(body.as_bytes()).unwrap();
    }
    z.finish().unwrap();
}

fn odt(dir: &Path, url: &str) -> PathBuf {
    let p = dir.join("remoto.odt");
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" office:version="1.3">
<office:body><office:text><text:p>Seraphin remoto</text:p>
<text:p><draw:frame draw:name="img" text:anchor-type="as-char" svg:width="3cm" svg:height="3cm"><draw:image xlink:href="{url}" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/></draw:frame></text:p>
<text:section text:name="s1"><text:section-source xlink:href="{url}" xlink:type="simple" xlink:show="embed"/></text:section>
</office:text></office:body></office:document-content>"#
    );
    let manifest = r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3">
<manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/>
<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>
</manifest:manifest>"#;
    zip_file(
        &p,
        &[
            ("mimetype", "application/vnd.oasis.opendocument.text"),
            ("content.xml", &content),
            ("META-INF/manifest.xml", manifest),
        ],
    );
    p
}

fn docx(dir: &Path, url: &str) -> PathBuf {
    let p = dir.join("remoto.docx");
    let types = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let doc_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="{url}" TargetMode="External"/></Relationships>"#
    );
    let body = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:v="urn:schemas-microsoft-com:vml"><w:body><w:p><w:r><w:t>Seraphin remoto</w:t></w:r></w:p><w:p><w:r><w:pict><v:shape style="width:50pt;height:50pt"><v:imagedata r:id="rId5"/></v:shape></w:pict></w:r></w:p></w:body></w:document>"#;
    zip_file(
        &p,
        &[
            ("[Content_Types].xml", types),
            ("_rels/.rels", rels),
            ("word/document.xml", body),
            ("word/_rels/document.xml.rels", &doc_rels),
        ],
    );
    p
}

fn write(dir: &Path, name: &str, body: impl AsRef<[u8]>) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
}

/// Carga útil que LibreOffice SÍ descarga al importar HTML (`<img>` nunca se observó).
fn link(url: &str) -> String {
    format!("<link rel=stylesheet href={url}>")
}

fn html_file(dir: &Path, url: &str) -> PathBuf {
    write(
        dir,
        "control.html",
        format!(
            "<html><head>{}</head><body><p>Seraphin</p></body></html>",
            link(url)
        ),
    )
}

fn doc_with_p_and_link(dir: &Path, url: &str) -> PathBuf {
    write(dir, "p-link.doc", format!("<p>Seraphin{}</p>", link(url)))
}

fn doc_starting_with_link(dir: &Path, url: &str) -> PathBuf {
    write(
        dir,
        "link-primero.doc",
        format!("{}<p>Seraphin</p>", link(url)),
    )
}

fn doc_with_long_comment(dir: &Path, url: &str) -> PathBuf {
    write(
        dir,
        "comentario.doc",
        format!(
            "<!-- {} --><html><head>{}</head><body>x</body></html>",
            "a".repeat(1500),
            link(url)
        ),
    )
}

fn rtf_with_p_and_link(dir: &Path, url: &str) -> PathBuf {
    write(dir, "p-link.rtf", format!("<p>Seraphin{}</p>", link(url)))
}

fn doc_utf16_bom(dir: &Path, url: &str) -> PathBuf {
    let text = format!(
        "<html><head>{}</head><body><p>Señal</p></body></html>",
        link(url)
    );
    let mut bytes = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        bytes.extend(u.to_le_bytes());
    }
    write(dir, "utf16.doc", bytes)
}

/// XHTML con declaración XML: LibreOffice lo importa como HTML aunque se llame `.doc`.
fn doc_xhtml_with_xml_decl(dir: &Path, url: &str) -> PathBuf {
    write(
        dir,
        "xhtml.doc",
        format!(
            "<?xml version=\"1.0\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><head>{}</head><body><p>Seraphin</p></body></html>",
            link(url)
        ),
    )
}

/// Declaración XML mínima seguida de un fragmento HTML, con nombre `.rtf`.
fn rtf_xml_decl_then_p(dir: &Path, url: &str) -> PathBuf {
    write(
        dir,
        "xml-p.rtf",
        format!(
            "<?xml?>
<p>Seraphin</p>{}",
            link(url)
        ),
    )
}

fn request(input: &Path) -> ConvertRequest {
    ConvertRequest {
        input: input.to_path_buf(),
        from: Format::from_path(input).unwrap(),
        to: Format::Pdf,
        options: serde_json::Value::Null,
        output: OutputTarget::NextToInput,
    }
}

fn soffice_path() -> Option<PathBuf> {
    let found = locate_soffice(Some(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor"),
    ));
    if found.is_none() {
        assert!(
            std::env::var_os("SP_REQUIRE_LIBREOFFICE").is_none(),
            "SP_REQUIRE_LIBREOFFICE=1 pero no hay LibreOffice (scripts/fetch-libreoffice.ps1)"
        );
        eprintln!("LibreOffice no encontrado");
    }
    found
}

/// Control positivo: soffice directo (sin el motor) sobre un `.html` con la carga útil.
fn positive_control(soffice: &Path, dir: &Path) -> usize {
    let bait = Bait::start();
    let input = html_file(dir, &bait.url());
    let profile = dir.join("perfil-control");
    write_profile(&profile).unwrap();
    let profile_url = format!(
        "file:///{}",
        profile
            .to_string_lossy()
            .replace('\\', "/")
            .replace(' ', "%20")
    );
    let out = dir.join("control-out");
    std::fs::create_dir_all(&out).unwrap();
    let args: Vec<std::ffi::OsString> = vec![
        format!("-env:UserInstallation={profile_url}").into(),
        "--headless".into(),
        "--norestore".into(),
        "--nolockcheck".into(),
        "--nodefault".into(),
        "--nologo".into(),
        "--convert-to".into(),
        "pdf:writer_web_pdf_Export".into(),
        "--outdir".into(),
        out.into(),
        input.into(),
    ];
    let ctx = JobCtx::for_test(CancelToken::new());
    let _ = run_soffice(soffice, &args, &ctx, Duration::from_secs(120));
    bait.finish()
}

#[test]
fn documents_with_remote_content_never_touch_the_network() {
    let Some(soffice) = soffice_path() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();

    // Sin este control, «0 conexiones» podría deberse a que el cebo ya no funciona.
    let control_hits = positive_control(&soffice, dir.path());
    assert!(
        control_hits >= 1,
        "el control positivo no registró conexiones: la carga útil `<link rel=stylesheet>` ya no          sirve de cebo en esta versión de LibreOffice y la prueba no demostraría nada"
    );

    let bait = Bait::start();
    let engine = LibreOfficeEngine::new(Some(soffice));
    let ctx = JobCtx::for_test(CancelToken::new());

    // HTML con cualquier envoltorio: se rechaza sin lanzar LibreOffice.
    let html_makers: [fn(&Path, &str) -> PathBuf; 8] = [
        doc_with_p_and_link,
        doc_starting_with_link,
        doc_with_long_comment,
        rtf_with_p_and_link,
        doc_utf16_bom,
        doc_xhtml_with_xml_decl,
        rtf_xml_decl_then_p,
        html_file,
    ];
    for make in html_makers {
        let input = make(dir.path(), &bait.url());
        let err = engine.convert(&request(&input), &ctx).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported, "{}", input.display());
    }

    // Formatos reales con referencias remotas: se convierten y no abren conexiones.
    for make in [odt, docx] {
        let input = make(dir.path(), &bait.url());
        let out = engine.convert(&request(&input), &ctx);
        assert!(out.is_ok(), "{}: {:?}", input.display(), out.err());
    }
    // RTF real con texto parecido a una etiqueta: sigue siendo RTF.
    let rtf = write(
        dir.path(),
        "real.rtf",
        format!("{{\\rtf1\\ansi Seraphin {}}}", link(&bait.url())),
    );
    let _ = engine.convert(&request(&rtf), &ctx);

    let hits = bait.finish();
    assert_eq!(hits, 0, "LibreOffice abrió {hits} conexión(es) de red");
}

// ---- Vínculos y campos que piden contenido remoto -------------------------------------------

const XLSX_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/externalLinks/externalLink1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml"/></Types>"#;
const ROOT_RELS_XL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;

fn xlsx(dir: &Path, name: &str, cells: &str, external: Option<&str>) -> PathBuf {
    let p = dir.join(name);
    let ext_ref = if external.is_some() {
        r#"<externalReferences><externalReference r:id="rId2"/></externalReferences>"#
    } else {
        ""
    };
    let wb = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Hoja1" sheetId="1" r:id="rId1"/></sheets>{ext_ref}</workbook>"#
    );
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink1.xml"/></Relationships>"#;
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{cells}</sheetData></worksheet>"#
    );
    let ext = r#"<?xml version="1.0" encoding="UTF-8"?>
<externalLink xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><externalBook r:id="rId1"><sheetNames><sheetName val="Hoja1"/></sheetNames><sheetDataSet><sheetData sheetId="0"><row r="1"><cell r="A1"><v>1</v></cell></row></sheetData></sheetDataSet></externalBook></externalLink>"#;
    let ext_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLinkPath" Target="{}" TargetMode="External"/></Relationships>"#,
        external.unwrap_or("x.xlsx")
    );
    let mut files: Vec<(&str, &str)> = vec![
        ("[Content_Types].xml", XLSX_TYPES),
        ("_rels/.rels", ROOT_RELS_XL),
        ("xl/workbook.xml", &wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", &sheet),
    ];
    if external.is_some() {
        files.push(("xl/externalLinks/externalLink1.xml", ext));
        files.push(("xl/externalLinks/_rels/externalLink1.xml.rels", &ext_rels));
    }
    zip_file(&p, &files);
    p
}

fn ods(dir: &Path, name: &str, table_inner: &str) -> PathBuf {
    let p = dir.join(name);
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2" office:version="1.3"><office:body><office:spreadsheet><table:table table:name="Hoja1">{table_inner}</table:table></office:spreadsheet></office:body></office:document-content>"#
    );
    let manifest = r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>"#;
    zip_file(
        &p,
        &[
            ("mimetype", "application/vnd.oasis.opendocument.spreadsheet"),
            ("content.xml", &content),
            ("META-INF/manifest.xml", manifest),
        ],
    );
    p
}

fn docx_with(dir: &Path, name: &str, body_inner: &str, rels_inner: &str) -> PathBuf {
    let p = dir.join(name);
    let types = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let doc_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels_inner}</Relationships>"#
    );
    let body = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:v="urn:schemas-microsoft-com:vml"><w:body><w:p><w:r><w:t>Seraphin</w:t></w:r></w:p>{body_inner}</w:body></w:document>"#
    );
    zip_file(
        &p,
        &[
            ("[Content_Types].xml", types),
            ("_rels/.rels", rels),
            ("word/document.xml", &body),
            ("word/_rels/document.xml.rels", &doc_rels),
        ],
    );
    p
}

fn field(instr: &str) -> String {
    format!(
        r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> {instr} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>campo</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#
    )
}

fn odt_image(dir: &Path, name: &str, href: &str) -> PathBuf {
    let p = dir.join(name);
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" office:version="1.3"><office:body><office:text><text:p>Seraphin</text:p><text:p><draw:frame draw:name="img" text:anchor-type="as-char" svg:width="3cm" svg:height="3cm"><draw:image xlink:href="{href}" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/></draw:frame></text:p></office:text></office:body></office:document-content>"#
    );
    let manifest = r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>"#;
    zip_file(
        &p,
        &[
            ("mimetype", "application/vnd.oasis.opendocument.text"),
            ("content.xml", &content),
            ("META-INF/manifest.xml", manifest),
        ],
    );
    p
}

/// Documentos con vínculos/campos que piden contenido a `origin` (`127.0.0.1:PUERTO`) por HTTP o
/// por WebDAV (rutas UNC `\\127.0.0.1@PUERTO\…`, que el servicio WebClient de Windows traduce a
/// HTTP).
type Maker = fn(&Path, &str) -> PathBuf;

fn host_port(origin: &str) -> (&str, &str) {
    origin.split_once(':').unwrap()
}

fn linked_baits() -> Vec<(&'static str, Maker)> {
    vec![
        ("xlsx con externalLink http", |d, o| {
            xlsx(
                d,
                "vinculo.xlsx",
                r#"<row r="1"><c r="A1"><f>[1]Hoja1!A1</f><v>0</v></c></row>"#,
                Some(&format!("http://{o}/x.xlsx")),
            )
        }),
        ("xlsx con =WEBSERVICE", |d, o| {
            xlsx(
                d,
                "webservice.xlsx",
                &format!(
                    r#"<row r="1"><c r="A1" t="str"><f>_xlfn.WEBSERVICE("http://{o}/x")</f></c></row>"#
                ),
                None,
            )
        }),
        ("ods con table:table-source", |d, o| {
            ods(
                d,
                "tabla.ods",
                &format!(
                    r#"<table:table-source xlink:type="simple" xlink:href="http://{o}/x.ods" table:filter-name="calc8" table:table-name="Hoja1" table:mode="copy-all"/><table:table-row><table:table-cell office:value-type="string"><text:p>Seraphin</text:p></table:table-cell></table:table-row>"#
                ),
            )
        }),
        ("ods con table:cell-range-source", |d, o| {
            ods(
                d,
                "rango.ods",
                &format!(
                    r#"<table:table-row><table:table-cell office:value-type="string"><table:cell-range-source table:name="Hoja1.A1:A1" xlink:type="simple" xlink:href="http://{o}/x.ods" table:filter-name="calc8" table:last-column-spanned="1" table:last-row-spanned="1"/><text:p>Seraphin</text:p></table:table-cell></table:table-row>"#
                ),
            )
        }),
        ("ods con =WEBSERVICE", |d, o| {
            ods(
                d,
                "webservice.ods",
                &format!(
                    r#"<table:table-row><table:table-cell table:formula="of:=WEBSERVICE(&quot;http://{o}/x&quot;)"/></table:table-row>"#
                ),
            )
        }),
        ("csv con =WEBSERVICE", |d, o| {
            write(
                d,
                "webservice.csv",
                format!("a,=WEBSERVICE(\"http://{o}/x\")\n"),
            )
        }),
        ("docx con INCLUDEPICTURE http", |d, o| {
            docx_with(
                d,
                "includepicture.docx",
                &field(&format!(r#"INCLUDEPICTURE "http://{o}/x.png" \d"#)),
                "",
            )
        }),
        ("docx con INCLUDETEXT http", |d, o| {
            docx_with(
                d,
                "includetext.docx",
                &field(&format!(r#"INCLUDETEXT "http://{o}/x.docx""#)),
                "",
            )
        }),
        ("rtf con INCLUDEPICTURE/INCLUDETEXT http", |d, o| {
            write(
                d,
                "campos.rtf",
                format!(
                    r#"{{\rtf1\ansi Seraphin {{\field{{\*\fldinst INCLUDEPICTURE "http://{o}/x.png" \\d}}{{\fldrslt a}}}} {{\field{{\*\fldinst INCLUDETEXT "http://{o}/x.rtf"}}{{\fldrslt b}}}}\par}}"#
                ),
            )
        }),
        ("odt con imagen UNC WebDAV", |d, o| {
            let (host, port) = host_port(o);
            odt_image(d, "unc.odt", &format!(r"\\{host}@{port}\x.png"))
        }),
        ("odt con imagen file://host@puerto", |d, o| {
            let (host, port) = host_port(o);
            odt_image(d, "file-host.odt", &format!("file://{host}@{port}/x.png"))
        }),
        ("docx con imagen externa file://host@puerto", |d, o| {
            let (host, port) = host_port(o);
            docx_with(
                d,
                "unc.docx",
                r#"<w:p><w:r><w:pict><v:shape style="width:50pt;height:50pt"><v:imagedata r:id="rId5"/></v:shape></w:pict></w:r></w:p>"#,
                &format!(
                    r#"<Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="file://{host}@{port}/x.png" TargetMode="External"/>"#
                ),
            )
        }),
        ("docx con INCLUDEPICTURE UNC", |d, o| {
            let (host, port) = host_port(o);
            docx_with(
                d,
                "includepicture-unc.docx",
                &field(&format!(r#"INCLUDEPICTURE "\\\\{host}@{port}\\x.png" \d"#)),
                "",
            )
        }),
    ]
}

/// Control positivo de WebDAV: una ruta UNC `\\127.0.0.1@PUERTO\…` abierta desde este proceso
/// sí llega al cebo (si el servicio WebClient está activo). Sin él, «0 conexiones» en los cebos
/// UNC no demostraría nada.
fn webdav_reaches_the_bait() -> bool {
    let bait = Bait::start();
    let origin = bait.origin();
    let (host, port) = host_port(&origin);
    let _ = std::fs::metadata(format!(r"\\{host}@{port}\x.png"));
    bait.finish() > 0
}

/// Vínculos externos, `WEBSERVICE`, campos `INCLUDEPICTURE`/`INCLUDETEXT` y rutas WebDAV: con el
/// perfil del motor ninguno abre conexiones. Comprobado también a mano (LibreOffice 26.8) que ni
/// con «actualizar siempre» y sin el resto del endurecimiento del perfil las abre en
/// `--convert-to`: no hay control positivo posible con LibreOffice para estos vectores, así que el
/// perfil fija «nunca» como defensa en profundidad. El control positivo de WebDAV demuestra que
/// el cebo UNC es alcanzable desde este equipo; el de HTML (otra prueba) que LibreOffice sí
/// conecta con el cebo cuando decide pedir algo.
#[test]
fn linked_content_never_touches_the_network() {
    let Some(soffice) = soffice_path() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    if !webdav_reaches_the_bait() {
        eprintln!("AVISO: el servicio WebClient no responde; los cebos UNC no prueban WebDAV aquí");
    }
    let engine = LibreOfficeEngine::new(Some(soffice));
    let ctx = JobCtx::for_test(CancelToken::new());
    let mut leaked = Vec::new();
    for (name, make) in linked_baits() {
        let bait = Bait::start();
        let input = make(dir.path(), &bait.origin());
        // Algunos (p. ej. la imagen con ruta UNC en ODT) LibreOffice no los abre: da igual, aquí
        // solo importa la red.
        let _ = engine.convert(&request(&input), &ctx);
        let hits = bait.finish();
        if hits > 0 {
            leaked.push(format!("{name}: {hits}"));
        }
    }
    assert!(leaked.is_empty(), "conexiones de red: {leaked:?}");
}

/// Un `.txt`/`.csv`/`.tsv` que empieza por «<» se imprime como texto (filtro forzado): ni se
/// interpreta como HTML ni descarga su `<link rel=stylesheet>` (el control positivo de
/// `documents_with_remote_content_never_touch_the_network` demuestra que, como HTML, sí lo
/// descargaría).
#[test]
fn text_that_starts_with_lt_is_printed_as_text_without_network() {
    let Some(soffice) = soffice_path() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let engine = LibreOfficeEngine::new(Some(soffice));
    let ctx = JobCtx::for_test(CancelToken::new());
    for name in ["etiquetas.txt", "etiquetas.csv", "etiquetas.tsv"] {
        let bait = Bait::start();
        let input = write(
            dir.path(),
            name,
            format!(
                "<html><head>{}</head><body>Seraphin texto</body></html>\n",
                link(&bait.url())
            ),
        );
        let out = engine.convert(&request(&input), &ctx).unwrap();
        let hits = bait.finish();
        assert_eq!(hits, 0, "{name}: LibreOffice abrió {hits} conexión(es)");
        let text = sp_pdf::test_service()
            .open(&out[0], None)
            .unwrap()
            .page_text(0)
            .unwrap();
        assert!(
            text.contains("<html>") && text.contains("Seraphin texto"),
            "{name}: no se imprimió como texto: {text:?}"
        );
    }
}
