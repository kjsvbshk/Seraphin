//! PDF de prueba, ejecución con comprobación de que la entrada no cambia y lectura de las salidas
//! con PDFium y lopdf. Sin `vendor/qpdf` las pruebas se saltan con `SKIP`; con
//! `SP_REQUIRE_QPDF=1` fallan.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use lopdf::{Document, Object, Stream, dictionary};
use pdfium_render::prelude::Pdfium;
use sp_core::{CancelToken, JobCtx, JobOutcome, OutputTarget, SpResult};
use sp_docops::{DocOp, Request, run};
use sp_organize::Qpdf;
use sp_pdf::PdfService;

pub fn qpdf() -> Option<Qpdf> {
    let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/qpdf/bin");
    if !vendor
        .join(format!("qpdf{}", std::env::consts::EXE_SUFFIX))
        .is_file()
    {
        assert!(
            std::env::var_os("SP_REQUIRE_QPDF").is_none_or(|v| v != "1"),
            "SP_REQUIRE_QPDF=1 y no hay vendor/qpdf/bin/qpdf.exe"
        );
        eprintln!("SKIP: sin vendor/qpdf (scripts/fetch-qpdf.ps1)");
        return None;
    }
    Some(Qpdf::locate(&vendor).unwrap())
}

macro_rules! qpdf_or_skip {
    () => {
        match common::qpdf() {
            Some(q) => q,
            None => return,
        }
    };
}

pub fn pdfium() -> &'static PdfService {
    static SERVICE: LazyLock<PdfService> = LazyLock::new(sp_pdf::test_service);
    &SERVICE
}

pub fn ctx() -> JobCtx {
    JobCtx::for_test(CancelToken::new())
}

// --- PDF de prueba -----------------------------------------------------------------------------

/// Un campo de texto de la primera página.
pub struct Field<'a> {
    pub value: &'a str,
    /// `/NeedAppearances` en el formulario.
    pub need_appearances: bool,
    /// Texto de la apariencia que trae el campo; `None` = sin apariencia.
    pub drawn: Option<&'a str>,
}

/// Qué lleva el PDF generado. Cada página dice `pagina<n>`.
#[derive(Default)]
pub struct Spec<'a> {
    pub pages: usize,
    pub field: Option<Field<'a>>,
    /// En la primera página: un enlace web y otro a la última página.
    pub links: bool,
    /// El enlace web trae además una apariencia.
    pub link_with_appearance: bool,
    pub signed: bool,
    pub bookmark: bool,
    pub attachment: bool,
}

pub fn spec(pages: usize) -> Spec<'static> {
    Spec {
        pages,
        ..Spec::default()
    }
}

fn utf16(text: &str) -> Object {
    let mut bytes = vec![0xFE, 0xFF];
    bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    Object::String(bytes, lopdf::StringFormat::Hexadecimal)
}

pub fn write(path: &Path, spec: &Spec<'_>) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    // Sin `/Encoding`: así qpdf no sabe escribir los acentos al generar apariencias.
    let font = d.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let resources = dictionary! { "Font" => dictionary! { "F1" => font } };
    let appearance = |text: &str| {
        Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form",
                "BBox" => vec![0.into(), 0.into(), 260.into(), 30.into()],
                "Resources" => resources.clone(),
            },
            format!("/Tx BMC BT /F1 12 Tf 2 10 Td ({text}) Tj ET EMC").into_bytes(),
        )
    };
    let ids: Vec<_> = (0..spec.pages).map(|_| d.new_object_id()).collect();
    let mut fields: Vec<Object> = Vec::new();
    for (i, &id) in ids.iter().enumerate() {
        let text = format!("BT /F1 14 Tf 20 250 Td (pagina{}) Tj ET", i + 1);
        let content = d.add_object(Stream::new(lopdf::Dictionary::new(), text.into_bytes()));
        let mut page = dictionary! {
            "Type" => "Page",
            "Parent" => tree,
            "MediaBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
            "Resources" => resources.clone(),
            "Contents" => content,
        };
        let mut annots: Vec<Object> = Vec::new();
        if i == 0 {
            if let Some(field) = &spec.field {
                let mut widget = dictionary! {
                    "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx",
                    "T" => Object::string_literal("nombre"), "V" => utf16(field.value),
                    "Rect" => vec![20.into(), 100.into(), 280.into(), 130.into()],
                    "P" => id, "F" => 4, "DA" => Object::string_literal("/F1 12 Tf 0 g"),
                };
                if let Some(drawn) = field.drawn {
                    let normal = d.add_object(appearance(drawn));
                    widget.set("AP", dictionary! { "N" => normal });
                }
                let widget = d.add_object(widget);
                fields.push(widget.into());
                annots.push(widget.into());
            }
            if spec.signed {
                let value = d.add_object(dictionary! {
                    "Type" => "Sig", "Filter" => "Adobe.PPKLite",
                    "Contents" => Object::string_literal("x"),
                });
                let widget = d.add_object(dictionary! {
                    "Type" => "Annot", "Subtype" => "Widget", "FT" => "Sig",
                    "T" => Object::string_literal("firma"), "V" => value,
                    "Rect" => vec![0.into(), 0.into(), 0.into(), 0.into()], "P" => id,
                });
                fields.push(widget.into());
                annots.push(widget.into());
            }
            if spec.links {
                let mut web = dictionary! {
                    "Type" => "Annot", "Subtype" => "Link",
                    "Rect" => vec![20.into(), 40.into(), 120.into(), 60.into()],
                    "A" => dictionary! {
                        "S" => "URI", "URI" => Object::string_literal("https://example.invalid/x"),
                    },
                };
                if spec.link_with_appearance {
                    let normal = d.add_object(appearance("enlace"));
                    web.set("AP", dictionary! { "N" => normal });
                }
                annots.push(d.add_object(web).into());
                // Directo en la lista, no como objeto aparte.
                annots.push(
                    dictionary! {
                        "Type" => "Annot", "Subtype" => "Link",
                        "Rect" => vec![130.into(), 40.into(), 200.into(), 60.into()],
                        "Dest" => vec![(*ids.last().unwrap()).into(), "Fit".into()],
                    }
                    .into(),
                );
            }
        }
        if !annots.is_empty() {
            page.set("Annots", annots);
        }
        d.objects.insert(id, page.into());
    }
    d.objects.insert(
        tree,
        dictionary! {
            "Type" => "Pages",
            "Count" => i64::try_from(spec.pages).unwrap(),
            "Kids" => ids.iter().map(|&id| id.into()).collect::<Vec<Object>>(),
        }
        .into(),
    );
    let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => tree };
    if !fields.is_empty() {
        let mut form = dictionary! {
            "Fields" => fields,
            "DR" => resources.clone(),
            "DA" => Object::string_literal("/F1 12 Tf 0 g"),
        };
        if spec.field.as_ref().is_some_and(|f| f.need_appearances) {
            form.set("NeedAppearances", true);
        }
        let form = d.add_object(form);
        catalog.set("AcroForm", form);
    }
    if spec.bookmark {
        let outlines = d.new_object_id();
        let item = d.add_object(dictionary! {
            "Title" => Object::string_literal("Capitulo"),
            "Parent" => outlines,
            "Dest" => vec![(*ids.last().unwrap()).into(), "Fit".into()],
        });
        d.objects.insert(
            outlines,
            dictionary! { "Type" => "Outlines", "First" => item, "Last" => item, "Count" => 1 }
                .into(),
        );
        catalog.set("Outlines", outlines);
    }
    if spec.attachment {
        let data = d.add_object(Stream::new(
            dictionary! { "Type" => "EmbeddedFile" },
            b"contenido-adjunto".to_vec(),
        ));
        let file = d.add_object(dictionary! {
            "Type" => "Filespec", "F" => Object::string_literal("nota.txt"),
            "EF" => dictionary! { "F" => data },
        });
        catalog.set(
            "Names",
            dictionary! { "EmbeddedFiles" => dictionary! {
                "Names" => vec![Object::string_literal("nota.txt"), file.into()],
            } },
        );
    }
    let catalog = d.add_object(catalog);
    d.trailer.set("Root", catalog);
    d.save(path).unwrap();
    path.to_path_buf()
}

/// Copia cifrada (AES-256) de `plain` con el nombre `name` en la misma carpeta.
pub fn encrypt(
    qpdf: &Qpdf,
    plain: &Path,
    name: &str,
    user: &str,
    owner: &str,
    restrictions: &[&str],
) -> PathBuf {
    let out = plain.with_file_name(name);
    let mut args = vec![
        "--encrypt".to_owned(),
        format!("--user-password={user}"),
        format!("--owner-password={owner}"),
        "--bits=256".to_owned(),
    ];
    args.extend(restrictions.iter().map(|&r| r.to_owned()));
    args.extend([
        "--".to_owned(),
        plain.to_str().unwrap().to_owned(),
        out.to_str().unwrap().to_owned(),
    ]);
    qpdf.run(&args, &ctx()).unwrap();
    out
}

// --- Ejecución ---------------------------------------------------------------------------------

pub fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Ejecuta junto a la entrada y comprueba que esta no cambia y que con error no aparece nada.
pub fn exec_with(
    qpdf: &Qpdf,
    op: &DocOp,
    input: &Path,
    password: Option<&str>,
    ctx: &JobCtx,
) -> SpResult<JobOutcome> {
    let dir = input.parent().unwrap();
    let (before, files) = (fs::read(input).unwrap(), listing(dir));
    let request = Request {
        input,
        password,
        images: &[],
        pdfium: pdfium(),
        certificate: None,
    };
    let result = run(qpdf, op, &request, &OutputTarget::NextToInput, ctx);
    assert!(fs::read(input).unwrap() == before, "la entrada cambió");
    if result.is_err() {
        assert_eq!(listing(dir), files, "quedó un archivo tras un error");
    }
    result
}

pub fn exec(qpdf: &Qpdf, op: &DocOp, input: &Path, password: Option<&str>) -> SpResult<JobOutcome> {
    exec_with(qpdf, op, input, password, &ctx())
}

/// La única salida de la operación.
pub fn output(outcome: &JobOutcome) -> &Path {
    assert_eq!(outcome.outputs.len(), 1);
    assert_eq!(outcome.engine.as_deref(), Some("qpdf"));
    assert_eq!(outcome.engines, ["qpdf"]);
    &outcome.outputs[0]
}

pub fn name(path: &Path) -> &str {
    path.file_name().unwrap().to_str().unwrap()
}

// --- Lectura de las salidas --------------------------------------------------------------------

/// Lo que PDFium ve en un PDF.
#[derive(Debug)]
pub struct Seen {
    /// Texto del contenido de cada página (sin lo que solo está en anotaciones).
    pub text: Vec<String>,
    /// Anotaciones de la primera página.
    pub annotations: usize,
    /// Enlaces de la primera página: la dirección web o `page<n>`.
    pub links: Vec<String>,
    pub encrypted: bool,
}

/// `None` si con esa contraseña no se abre.
pub fn try_read(path: &Path, password: Option<&str>) -> Option<Seen> {
    let encrypted = pdfium().open(path, password).ok()?.is_encrypted();
    let bytes = fs::read(path).unwrap();
    let library = Pdfium::default();
    let doc = library.load_pdf_from_byte_slice(&bytes, password).ok()?;
    let mut seen = Seen {
        text: Vec::new(),
        annotations: 0,
        links: Vec::new(),
        encrypted,
    };
    for (i, page) in doc.pages().iter().enumerate() {
        seen.text.push(page.text().unwrap().all().trim().to_owned());
        if i == 0 {
            seen.annotations = page.annotations().len();
            for link in page.links().iter() {
                let uri = link
                    .action()
                    .and_then(|a| a.as_uri_action().and_then(|u| u.uri().ok()));
                let target = uri.unwrap_or_else(|| {
                    let page = link.destination().unwrap().page_index().unwrap();
                    format!("page{}", page + 1)
                });
                seen.links.push(target);
            }
        }
    }
    Some(seen)
}

pub fn read(path: &Path, password: Option<&str>) -> Seen {
    try_read(path, password).expect("no se pudo abrir la salida")
}

/// Píxeles oscuros en el rectángulo del campo (de 20,100 a 280,130 en una página de 300×300).
pub fn ink_in_field(path: &Path) -> usize {
    let image = pdfium()
        .open(path, None)
        .unwrap()
        .render_page(0, 300)
        .unwrap();
    (20..280)
        .flat_map(|x| (171..199).map(move |y| (x, y)))
        .filter(|&(x, y)| image.get_pixel(x, y).0[0] < 160)
        .count()
}

// --- veraPDF -----------------------------------------------------------------------------------

/// Cuánto montón se le deja a Java: el equipo va justo de memoria.
const VERAPDF_HEAP: &str = "-Xmx768m";

/// El jar de veraPDF (`SP_VERAPDF_JAR` o `vendor-dev/verapdf/`, ver `scripts/fetch-verapdf.ps1`) y
/// el `java` con que ejecutarlo. Sin ellos las pruebas se saltan con `SKIP`; con
/// `SP_REQUIRE_VERAPDF=1` fallan.
pub fn verapdf() -> Option<(PathBuf, PathBuf)> {
    let jar = std::env::var_os("SP_VERAPDF_JAR")
        .map(PathBuf::from)
        .or_else(|| {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor-dev/verapdf");
            fs::read_dir(dir).ok()?.find_map(|e| {
                let path = e.ok()?.path();
                let name = path.file_name()?.to_str()?;
                (name.starts_with("greenfield-apps-") && name.ends_with(".jar")).then_some(path)
            })
        })
        .filter(|jar| jar.is_file());
    let java = std::env::var_os("JAVA_HOME")
        .map(|home| {
            PathBuf::from(home)
                .join("bin")
                .join(format!("java{}", std::env::consts::EXE_SUFFIX))
        })
        .filter(|java| java.is_file())
        .unwrap_or_else(|| PathBuf::from("java"));
    let found = jar.filter(|_| {
        std::process::Command::new(&java)
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success())
    });
    if found.is_none() {
        assert!(
            std::env::var_os("SP_REQUIRE_VERAPDF").is_none_or(|v| v != "1"),
            "SP_REQUIRE_VERAPDF=1 y no hay veraPDF (scripts/fetch-verapdf.ps1) o Java"
        );
        eprintln!("SKIP: sin veraPDF (scripts/fetch-verapdf.ps1)");
    }
    found.map(|jar| (java, jar))
}

/// Valida `pdf` como PDF/A-2b con veraPDF, un archivo cada vez. `Err` lleva las reglas que fallan
/// (cláusula, prueba y cuántas veces).
pub fn validate_2b(verapdf: &(PathBuf, PathBuf), pdf: &Path) -> Result<(), String> {
    validate_as(verapdf, pdf, "2b")
}

/// Como [`validate_2b`], con el nivel `flavour` de veraPDF (`1b`, `2b`…).
pub fn validate_as(verapdf: &(PathBuf, PathBuf), pdf: &Path, flavour: &str) -> Result<(), String> {
    let (java, jar) = verapdf;
    let output = std::process::Command::new(java)
        .arg(VERAPDF_HEAP)
        .arg("-cp")
        .arg(jar)
        .arg("org.verapdf.apps.GreenfieldCliWrapper")
        .args([
            "-f",
            flavour,
            "--format",
            "xml",
            "--maxfailuresdisplayed",
            "1",
        ])
        .arg(pdf)
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stdout);
    if report.contains("isCompliant=\"true\"") {
        return Ok(());
    }
    let failed: Vec<String> = report
        .split("<rule ")
        .skip(1)
        .filter(|rule| rule.contains("status=\"failed\""))
        .map(|rule| {
            let attr = |name: &str| {
                rule.split(&format!("{name}=\""))
                    .nth(1)
                    .and_then(|r| r.split('"').next())
                    .unwrap_or("?")
                    .to_owned()
            };
            let description = rule
                .split("<description>")
                .nth(1)
                .and_then(|r| r.split('<').next())
                .unwrap_or("");
            format!(
                "{}-{} x{}: {description}",
                attr("clause"),
                attr("testNumber"),
                attr("failedChecks")
            )
        })
        .collect();
    if failed.is_empty() {
        Err(format!(
            "veraPDF no validó (salida {}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
                .chars()
                .take(800)
                .collect::<String>()
        ))
    } else {
        Err(failed.join("\n"))
    }
}

/// Las reglas (`cláusula-prueba`, p. ej. `6.2.4.3-2`) que veraPDF da por incumplidas en `pdf` como
/// PDF/A-2b; `None` si veraPDF no pudo leerlo.
pub fn failed_rules(verapdf: &(PathBuf, PathBuf), pdf: &Path) -> Option<Vec<String>> {
    let (java, jar) = verapdf;
    let output = std::process::Command::new(java)
        .arg(VERAPDF_HEAP)
        .arg("-cp")
        .arg(jar)
        .arg("org.verapdf.apps.GreenfieldCliWrapper")
        .args(["-f", "2b", "--format", "xml", "--maxfailuresdisplayed", "1"])
        .arg(pdf)
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stdout);
    if !report.contains("isCompliant=") {
        return None;
    }
    Some(
        report
            .split("<rule ")
            .skip(1)
            .filter(|rule| rule.contains("status=\"failed\""))
            .map(|rule| {
                let attr = |name: &str| {
                    rule.split(&format!("{name}=\""))
                        .nth(1)
                        .and_then(|r| r.split('"').next())
                        .unwrap_or("?")
                        .to_owned()
                };
                format!("{}-{}", attr("clause"), attr("testNumber"))
            })
            .collect(),
    )
}
