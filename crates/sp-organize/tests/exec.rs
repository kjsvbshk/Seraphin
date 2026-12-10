//! Ejecución del plan contra el `qpdf.exe` real, releyendo las salidas con PDFium (orden, giro) y
//! con lopdf (lo que queda dentro del archivo). Sin `vendor/qpdf` se saltan con `SKIP`; con
//! `SP_REQUIRE_QPDF=1` fallan.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use pdfium_render::prelude::{PdfPageRenderRotation, Pdfium};
use sp_core::{CancelToken, ErrorCode, JobCtx, JobOutcome, OutputTarget, SpResult};
use sp_organize::{Input, ItemSpec, Operation, Qpdf, SplitMode, run};

fn qpdf() -> Option<Qpdf> {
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
        match qpdf() {
            Some(q) => q,
            None => return,
        }
    };
}

// --- PDF de prueba -----------------------------------------------------------------------------

/// Qué lleva el PDF generado. Cada página dice `<tag><n>`.
#[derive(Default)]
struct Spec<'a> {
    tag: &'a str,
    pages: usize,
    /// `/Rotate` en el árbol de páginas (heredado).
    tree_rotate: i64,
    /// `/Rotate` propio de la página 2.
    second_rotate: i64,
    /// Campo de texto en la página 1 con este valor.
    field: Option<&'a str>,
    /// Nota (anotación de texto) en la página 1.
    note: Option<&'a str>,
    bookmark: bool,
    attachment: bool,
    signed: bool,
    /// Una capa oculta (`/OCProperties`).
    hidden_layer: bool,
    /// Cada página lleva su propio `/Resources` con los XObject de **todas** (dibuja el suyo,
    /// que dice `XO-<tag><n>`).
    all_xobjects: bool,
    /// Etiquetado: por página, un elemento con `/Alt`, `/ActualText` y un flujo de contenido
    /// marcado (`ALT-`, `REAL-` y `MCR-<tag><n>`).
    tagged: bool,
    /// Título en `/Info`.
    title: Option<&'a str>,
    /// Cada página usa una fuente Type 3 cuyo glifo (sin `/Resources` propio) dibuja
    /// `/Im<n> Do`, un XObject de los recursos de la página (dice `T3IM-<tag><n>`).
    type3: bool,
}

fn doc(tag: &str, pages: usize) -> Spec<'_> {
    Spec {
        tag,
        pages,
        ..Spec::default()
    }
}

fn write(path: &Path, spec: &Spec<'_>) -> PathBuf {
    let mut d = Document::with_version("1.6");
    let tree = d.new_object_id();
    let font = d.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let ids: Vec<_> = (0..spec.pages).map(|_| d.new_object_id()).collect();
    let mut fields: Vec<Object> = Vec::new();
    let form = |text: String| {
        Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form",
                "BBox" => vec![0.into(), 0.into(), 10.into(), 10.into()],
            },
            text.into_bytes(),
        )
    };
    let mut xobjects = Dictionary::new();
    if spec.all_xobjects {
        for i in 1..=spec.pages {
            let id = d.add_object(form(format!("%XO-{}{i}", spec.tag)));
            xobjects.set(format!("X{i}"), id);
        }
    }
    for (i, &id) in ids.iter().enumerate() {
        let mut text = format!("BT /F1 20 Tf 20 150 Td ({}{}) Tj ET", spec.tag, i + 1);
        let mut resources = dictionary! { "Font" => dictionary! { "F1" => font } };
        if spec.all_xobjects {
            text.push_str(&format!(" /X{} Do", i + 1));
            resources.set("XObject", xobjects.clone());
        }
        if spec.type3 {
            let n = i + 1;
            let image = d.add_object(form(format!("%T3IM-{}{n}", spec.tag)));
            let glyph = d.add_object(Stream::new(
                Dictionary::new(),
                format!("1000 0 0 0 750 750 d1 /Im{n} Do").into_bytes(),
            ));
            let t3 = d.add_object(dictionary! {
                "Type" => "Font", "Subtype" => "Type3",
                "FontBBox" => vec![0.into(), 0.into(), 750.into(), 750.into()],
                "FontMatrix" => vec![0.001.into(), 0.into(), 0.into(), 0.001.into(), 0.into(), 0.into()],
                "CharProcs" => dictionary! { "g" => glyph },
                "Encoding" => dictionary! {
                    "Type" => "Encoding", "Differences" => vec![97.into(), "g".into()],
                },
                "FirstChar" => 97, "LastChar" => 97, "Widths" => vec![1000.into()],
            });
            text.push_str(" BT /T3 20 Tf 20 100 Td (a) Tj ET");
            resources.set("Font", dictionary! { "F1" => font, "T3" => t3 });
            resources.set("XObject", dictionary! { format!("Im{n}") => image });
        }
        let content = d.add_object(Stream::new(Dictionary::new(), text.into_bytes()));
        let mut page = dictionary! {
            "Type" => "Page",
            "Parent" => tree,
            "MediaBox" => vec![0.into(), 0.into(), 200.into(), 300.into()],
            "Resources" => resources,
            "Contents" => content,
        };
        if i == 1 && spec.second_rotate != 0 {
            page.set("Rotate", spec.second_rotate);
        }
        let mut annots: Vec<Object> = Vec::new();
        if i == 0 {
            let widget = |kind: &str, name: &str, value: Object| {
                dictionary! {
                    "Type" => "Annot", "Subtype" => "Widget", "FT" => kind,
                    "T" => Object::string_literal(name), "V" => value,
                    "Rect" => vec![10.into(), 10.into(), 100.into(), 30.into()],
                    "P" => id, "DA" => Object::string_literal("/F1 10 Tf 0 g"),
                }
            };
            if let Some(value) = spec.field {
                let w = d.add_object(widget("Tx", "nombre", Object::string_literal(value)));
                fields.push(w.into());
                annots.push(w.into());
            }
            if spec.signed {
                let value = d.add_object(dictionary! {
                    "Type" => "Sig", "Filter" => "Adobe.PPKLite",
                    "Contents" => Object::string_literal("x"),
                });
                let w = d.add_object(widget("Sig", "firma", value.into()));
                fields.push(w.into());
                annots.push(w.into());
            }
            if let Some(note) = spec.note {
                let a = d.add_object(dictionary! {
                    "Type" => "Annot", "Subtype" => "Text",
                    "Rect" => vec![50.into(), 50.into(), 70.into(), 70.into()],
                    "Contents" => Object::string_literal(note),
                });
                annots.push(a.into());
            }
        }
        if !annots.is_empty() {
            page.set("Annots", annots);
        }
        d.objects.insert(id, page.into());
    }
    let mut root = dictionary! {
        "Type" => "Pages",
        "Count" => i64::try_from(spec.pages).unwrap(),
        "Kids" => ids.iter().map(|&id| id.into()).collect::<Vec<Object>>(),
    };
    if spec.tree_rotate != 0 {
        root.set("Rotate", spec.tree_rotate);
    }
    d.objects.insert(tree, root.into());
    let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => tree };
    if !fields.is_empty() {
        let form = d.add_object(dictionary! {
            "Fields" => fields,
            "DR" => dictionary! { "Font" => dictionary! { "F1" => font } },
            "DA" => Object::string_literal("/F1 10 Tf 0 g"),
        });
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
    if spec.hidden_layer {
        let layer = d.add_object(
            dictionary! { "Type" => "OCG", "Name" => Object::string_literal("oculta") },
        );
        catalog.set(
            "OCProperties",
            dictionary! {
                "OCGs" => vec![layer.into()],
                "D" => dictionary! { "OFF" => vec![layer.into()] },
            },
        );
    }
    if spec.tagged {
        let tree_root = d.new_object_id();
        let elements: Vec<Object> = ids
            .iter()
            .enumerate()
            .map(|(i, &page)| {
                let n = i + 1;
                let marked = d.add_object(form(format!("%MCR-{}{n}", spec.tag)));
                d.add_object(dictionary! {
                    "Type" => "StructElem", "S" => "Figure", "P" => tree_root, "Pg" => page,
                    "Alt" => Object::string_literal(format!("ALT-{}{n}", spec.tag)),
                    "ActualText" => Object::string_literal(format!("REAL-{}{n}", spec.tag)),
                    "K" => dictionary! { "Type" => "MCR", "Stm" => marked, "MCID" => 0 },
                })
                .into()
            })
            .collect();
        d.objects.insert(
            tree_root,
            dictionary! { "Type" => "StructTreeRoot", "K" => elements }.into(),
        );
        catalog.set("StructTreeRoot", tree_root);
        catalog.set("MarkInfo", dictionary! { "Marked" => true });
    }
    let catalog = d.add_object(catalog);
    d.trailer.set("Root", catalog);
    if let Some(title) = spec.title {
        let info = d.add_object(dictionary! { "Title" => Object::string_literal(title) });
        d.trailer.set("Info", info);
    }
    d.save(path).unwrap();
    path.to_path_buf()
}

/// Copia cifrada (AES-256) de `plain`, con el nombre `name` en la misma carpeta.
fn encrypt(qpdf: &Qpdf, plain: &Path, name: &str, password: &str) -> PathBuf {
    let out = plain.with_file_name(name);
    let args = [
        "--encrypt".to_owned(),
        format!("--user-password={password}"),
        "--owner-password=dueno".to_owned(),
        "--bits=256".to_owned(),
        "--".to_owned(),
        plain.to_str().unwrap().to_owned(),
        out.to_str().unwrap().to_owned(),
    ];
    qpdf.run(&args, &ctx()).unwrap();
    out
}

// --- Lectura de las salidas --------------------------------------------------------------------

fn pdfium_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Page {
    text: String,
    angle: u32,
    /// Tamaño que se ve (ya girado), en puntos redondeados.
    size: (i32, i32),
}

/// Las páginas de un PDF según PDFium.
fn pages(path: &Path, password: Option<&str>) -> Vec<Page> {
    let _guard = pdfium_lock();
    // Asegura el enlace con la DLL de `vendor/pdfium`.
    let _service = sp_pdf::test_service();
    let pdfium = Pdfium::default();
    let bytes = fs::read(path).unwrap();
    let doc = pdfium.load_pdf_from_byte_slice(&bytes, password).unwrap();
    doc.pages()
        .iter()
        .map(|p| Page {
            text: p.text().unwrap().all().trim().to_owned(),
            angle: match p.rotation().unwrap() {
                PdfPageRenderRotation::None => 0,
                PdfPageRenderRotation::Degrees90 => 90,
                PdfPageRenderRotation::Degrees180 => 180,
                PdfPageRenderRotation::Degrees270 => 270,
            },
            size: (
                p.width().value.round() as i32,
                p.height().value.round() as i32,
            ),
        })
        .collect()
}

fn texts(path: &Path) -> Vec<String> {
    pages(path, None).into_iter().map(|p| p.text).collect()
}

fn angles(path: &Path) -> Vec<u32> {
    pages(path, None).into_iter().map(|p| p.angle).collect()
}

/// Todo lo que el archivo lleva dentro (objetos y flujos descomprimidos), se vea o no.
fn everything(path: &Path) -> String {
    let doc = Document::load(path).unwrap();
    let mut all = String::new();
    for object in doc.objects.values() {
        match object {
            Object::Stream(s) => {
                let content = s
                    .decompressed_content()
                    .unwrap_or_else(|_| s.content.clone());
                all.push_str(&format!("{:?}", s.dict));
                all.push_str(&String::from_utf8_lossy(&content));
            }
            // `Debug` de lopdf escribe las cadenas como texto.
            other => all.push_str(&format!("{other:?}")),
        }
        all.push('\n');
    }
    all
}

fn has_layers(path: &Path) -> bool {
    Document::load(path)
        .unwrap()
        .catalog()
        .unwrap()
        .has(b"OCProperties")
}

// --- Ayudas ------------------------------------------------------------------------------------

fn ctx() -> JobCtx {
    JobCtx::for_test(CancelToken::new())
}

fn input(path: &Path) -> Input {
    Input {
        path: path.to_path_buf(),
        password: None,
        position: None,
    }
}

fn locked(path: &Path, password: &str) -> Input {
    Input {
        path: path.to_path_buf(),
        password: Some(password.to_owned()),
        position: None,
    }
}

/// Ejecuta junto a la entrada y comprueba que no cambia ningún byte de las entradas.
fn exec(qpdf: &Qpdf, op: &Operation, inputs: &[Input]) -> SpResult<JobOutcome> {
    let before: Vec<Vec<u8>> = inputs.iter().map(|i| fs::read(&i.path).unwrap()).collect();
    let result = run(qpdf, op, inputs, &OutputTarget::NextToInput, &ctx());
    for (i, bytes) in inputs.iter().zip(before) {
        assert!(fs::read(&i.path).unwrap() == bytes, "una entrada cambió");
    }
    result
}

/// La única salida de la operación.
fn output(outcome: &JobOutcome) -> &Path {
    assert_eq!(outcome.outputs.len(), 1);
    assert_eq!(outcome.engine.as_deref(), Some("qpdf"));
    assert_eq!(outcome.engines, ["qpdf"]);
    &outcome.outputs[0]
}

fn name(path: &Path) -> &str {
    path.file_name().unwrap().to_str().unwrap()
}

fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn unzip(zip: &Path, into: &Path) -> Vec<PathBuf> {
    let mut archive = zip::ZipArchive::new(fs::File::open(zip).unwrap()).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut entry = archive.by_index(i).unwrap();
            let path = into.join(entry.name().unwrap().as_ref());
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            fs::write(&path, bytes).unwrap();
            path
        })
        .collect()
}

/// Un aviso por cada palabra, y ninguno más.
fn assert_notices(outcome: &JobOutcome, words: &[&str]) {
    assert_eq!(outcome.notices.len(), words.len(), "{:?}", outcome.notices);
    for word in words {
        assert!(
            outcome.notices.iter().any(|n| n.contains(word)),
            "falta «{word}» en {:?}",
            outcome.notices
        );
    }
}

fn extract(pages: &str) -> Operation {
    Operation::Extract {
        pages: pages.into(),
    }
}

fn item(source: usize, page: u32, rotate: u16) -> ItemSpec {
    ItemSpec::Page {
        source,
        page,
        rotate,
    }
}

fn blank(width: f32, height: f32) -> ItemSpec {
    ItemSpec::Blank {
        blank: [width, height],
    }
}

fn split_each() -> Operation {
    Operation::Split {
        mode: SplitMode::Each,
    }
}

// --- Operaciones -------------------------------------------------------------------------------

#[test]
fn merge_joins_in_order() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &doc("A", 2));
    let b = write(&tmp.path().join("b.pdf"), &doc("B", 3));

    let out = exec(&q, &Operation::Merge, &[input(&b), input(&a)]).unwrap();

    assert_eq!(name(output(&out)), "b-unido.pdf");
    assert_eq!(texts(output(&out)), ["B1", "B2", "B3", "A1", "A2"]);
    assert_notices(&out, &[]);
}

#[test]
fn merge_keeps_fields_and_notes_and_says_what_is_lost() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            field: Some("Ana"),
            note: Some("nota-a"),
            bookmark: true,
            attachment: true,
            ..doc("A", 1)
        },
    );
    let plain = write(
        &tmp.path().join("plano.pdf"),
        &Spec {
            field: Some("Berta"),
            ..doc("B", 1)
        },
    );
    let b = encrypt(&q, &plain, "b.pdf", "secreto");

    let out = exec(&q, &Operation::Merge, &[input(&a), locked(&b, "secreto")]).unwrap();

    let merged = output(&out);
    // Se abre sin contraseña: la copia no queda protegida.
    assert_eq!(texts(merged), ["A1", "B1"]);
    let all = everything(merged);
    for kept in ["Ana", "Berta", "nota-a"] {
        assert!(all.contains(kept), "se perdió {kept}");
    }
    assert_notices(&out, &["marcadores", "adjuntos", "contraseña"]);
}

#[test]
fn single_source_keeps_bookmarks_attachments_fields_and_notes() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            field: Some("Ana"),
            note: Some("nota-a"),
            bookmark: true,
            attachment: true,
            ..doc("A", 3)
        },
    );

    let out = exec(&q, &extract("1,3"), &[input(&a)]).unwrap();

    assert_eq!(name(output(&out)), "a-extraido.pdf");
    let all = everything(output(&out));
    for kept in ["Ana", "nota-a", "Capitulo", "contenido-adjunto"] {
        assert!(all.contains(kept), "se perdió {kept}");
    }
    assert_notices(&out, &["pueden incluir"]);
}

#[test]
fn hidden_layers_are_kept_alone_and_reported_when_combining() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            hidden_layer: true,
            ..doc("A", 2)
        },
    );
    let b = write(&tmp.path().join("b.pdf"), &doc("B", 1));
    let protected = encrypt(&q, &a, "c.pdf", "secreto");

    let alone = exec(&q, &extract("1"), &[input(&a)]).unwrap();
    assert!(has_layers(output(&alone)));
    assert_notices(&alone, &[]);

    let merged = exec(&q, &Operation::Merge, &[input(&b), input(&a)]).unwrap();
    assert!(!has_layers(output(&merged)));
    assert_notices(&merged, &["capas"]);

    let inputs = [locked(&protected, "secreto"), input(&b)];
    let merged = exec(&q, &Operation::Merge, &inputs).unwrap();
    assert_notices(&merged, &["capas", "contraseña"]);
}

#[test]
fn organize_using_one_of_several_inputs_keeps_its_bookmarks() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &doc("A", 1));
    let b = write(
        &tmp.path().join("b.pdf"),
        &Spec {
            bookmark: true,
            ..doc("B", 2)
        },
    );
    let op = Operation::Organize {
        items: vec![item(1, 2, 0), item(1, 1, 0)],
    };

    let out = exec(&q, &op, &[input(&a), input(&b)]).unwrap();

    assert_eq!(name(output(&out)), "a-organizado.pdf");
    assert_eq!(texts(output(&out)), ["B2", "B1"]);
    assert!(everything(output(&out)).contains("Capitulo"));
    assert_notices(&out, &[]);
}

#[test]
fn split_each_gives_a_zip_of_parts() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("informe é.pdf"), &doc("A", 3));

    let out = exec(&q, &split_each(), &[input(&a)]).unwrap();

    let zip = output(&out);
    assert_eq!(name(zip), "informe é-dividido.zip");
    let unpacked = tempfile::tempdir().unwrap();
    let parts = unzip(zip, unpacked.path());
    let names: Vec<_> = parts.iter().map(|p| name(p)).collect();
    assert_eq!(
        names,
        [
            "informe é-parte-1.pdf",
            "informe é-parte-2.pdf",
            "informe é-parte-3.pdf"
        ]
    );
    for (i, part) in parts.iter().enumerate() {
        assert_eq!(texts(part), [format!("A{}", i + 1)]);
    }
    assert_eq!(
        listing(tmp.path()),
        ["informe é-dividido.zip", "informe é.pdf"]
    );
}

#[test]
fn split_with_one_range_gives_a_single_pdf() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &doc("A", 4));
    let op = Operation::Split {
        mode: SplitMode::Ranges(vec!["2-3".into()]),
    };

    let out = exec(&q, &op, &[input(&a)]).unwrap();

    assert_eq!(name(output(&out)), "a-dividido.pdf");
    assert_eq!(texts(output(&out)), ["A2", "A3"]);
}

#[test]
fn extract_follows_the_written_order() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &doc("A", 5));

    let out = exec(&q, &extract("5-3, 1, 1, 2-4"), &[input(&a)]).unwrap();

    assert_eq!(
        texts(output(&out)),
        ["A5", "A4", "A3", "A1", "A1", "A2", "A3", "A4"]
    );
}

#[test]
fn deleted_pages_leave_nothing_inside_the_file() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            field: Some("VALORSECRETO"),
            note: Some("NOTASECRETA"),
            bookmark: true,
            ..doc("PAGINA", 3)
        },
    );
    // La comprobación ve lo que hay que quitar.
    assert!(everything(&a).contains("VALORSECRETO"));

    let out = exec(&q, &Operation::Delete { pages: "1".into() }, &[input(&a)]).unwrap();

    assert_eq!(name(output(&out)), "a-sin-paginas.pdf");
    assert_eq!(texts(output(&out)), ["PAGINA2", "PAGINA3"]);
    let all = everything(output(&out));
    assert!(all.contains("PAGINA2"));
    for gone in ["PAGINA1", "VALORSECRETO", "NOTASECRETA"] {
        assert!(!all.contains(gone), "sigue dentro: {gone}");
    }
}

#[test]
fn rotation_adds_to_the_existing_and_inherited_angle() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            tree_rotate: 90,
            second_rotate: 270,
            ..doc("A", 3)
        },
    );
    let op = Operation::Rotate {
        rotations: [(1, 90), (2, 180)].into(),
    };

    let out = exec(&q, &op, &[input(&a)]).unwrap();

    assert_eq!(name(output(&out)), "a-rotado.pdf");
    assert_eq!(angles(output(&out)), [180, 90, 90]);
    assert_eq!(texts(output(&out)), ["A1", "A2", "A3"]);
}

#[test]
fn organize_with_blank_and_repeated_pages_rotated_differently() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            field: Some("Ana"),
            ..doc("A", 2)
        },
    );
    let op = Operation::Organize {
        items: vec![
            item(0, 1, 0),
            item(0, 1, 90),
            blank(400.0, 100.5),
            item(0, 1, 180),
            item(0, 2, 270),
            blank(400.0, 100.5),
            blank(50.0, 60.0),
        ],
    };

    let out = exec(&q, &op, &[input(&a)]).unwrap();

    let got = pages(output(&out), None);
    let texts: Vec<_> = got.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(texts, ["A1", "A1", "", "A1", "A2", "", ""]);
    let angles: Vec<_> = got.iter().map(|p| p.angle).collect();
    assert_eq!(angles, [0, 90, 0, 180, 270, 0, 0]);
    assert_eq!(got[2].size, (400, 101));
    assert_eq!(got[5].size, (400, 101));
    assert_eq!(got[6].size, (50, 60));
    assert!(everything(output(&out)).contains("Ana"));
}

#[test]
fn organize_mixes_sources_and_blanks() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let password = "clave con espacios @ñ";
    let a = write(&tmp.path().join("a.pdf"), &doc("A", 2));
    let plain = write(&tmp.path().join("b.pdf"), &doc("B", 1));
    let b = encrypt(&q, &plain, "c.pdf", password);
    let op = Operation::Organize {
        items: vec![
            item(1, 1, 90),
            item(0, 2, 0),
            blank(200.0, 200.0),
            item(1, 1, 0),
        ],
    };

    let out = exec(&q, &op, &[input(&a), locked(&b, password)]).unwrap();

    assert_eq!(texts(output(&out)), ["B1", "A2", "", "B1"]);
    assert_eq!(angles(output(&out)), [90, 0, 0, 0]);
    assert_notices(&out, &["contraseña"]);
}

#[test]
fn only_blank_pages() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &doc("A", 1));
    let op = Operation::Organize {
        items: vec![blank(100.0, 200.0)],
    };

    let out = exec(&q, &op, &[input(&a)]).unwrap();

    assert_eq!(texts(output(&out)), [""]);
    assert_eq!(pages(output(&out), None)[0].size, (100, 200));
}

#[test]
fn single_encrypted_source_stays_protected() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let plain = write(&tmp.path().join("plano.pdf"), &doc("A", 3));
    let a = encrypt(&q, &plain, "a.pdf", "secreto");
    let op = Operation::Organize {
        items: vec![item(0, 3, 90), blank(200.0, 200.0), item(0, 1, 0)],
    };

    let out = exec(&q, &op, &[locked(&a, "secreto")]).unwrap();

    let copy = output(&out);
    {
        let _guard = pdfium_lock();
        let service = sp_pdf::test_service();
        assert_eq!(
            service.open(copy, None).unwrap_err().code,
            ErrorCode::Password
        );
    }
    let got: Vec<_> = pages(copy, Some("secreto"))
        .into_iter()
        .map(|p| p.text)
        .collect();
    assert_eq!(got, ["A3", "", "A1"]);
    assert_notices(&out, &[]);
}

#[test]
fn missing_or_wrong_password_leaves_no_output_and_is_not_echoed() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let plain = write(&tmp.path().join("plano.pdf"), &doc("A", 1));
    let a = encrypt(&q, &plain, "a.pdf", "secreto");

    for i in [input(&a), locked(&a, "equivocada-123")] {
        let error = exec(&q, &extract("1"), &[i]).unwrap_err();
        assert_eq!(error.code, ErrorCode::Password);
        assert!(!format!("{error:?}").contains("equivocada"));
    }
    assert_eq!(listing(tmp.path()), ["a.pdf", "plano.pdf"]);
    assert!(!format!("{:?}", locked(&a, "equivocada-123")).contains("equivocada"));
}

#[test]
fn signed_documents_are_processed_with_a_notice() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            signed: true,
            ..doc("A", 2)
        },
    );
    let protected = encrypt(&q, &a, "b.pdf", "secreto");

    for i in [input(&a), locked(&protected, "secreto")] {
        let out = exec(&q, &extract("1"), &[i]).unwrap();
        // El campo de firma también es un formulario que va en la copia.
        assert_notices(&out, &["firma digital", "formularios"]);
    }
}

#[test]
fn damaged_but_recoverable_gives_output_and_a_notice() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &doc("A", 2));
    let mut bytes = fs::read(&a).unwrap();
    let at = bytes.windows(9).rposition(|w| w == b"startxref").unwrap();
    bytes.truncate(at);
    fs::write(&a, bytes).unwrap();

    let out = exec(&q, &extract("2"), &[input(&a)]).unwrap();

    assert_eq!(texts(output(&out)), ["A2"]);
    assert_notices(&out, &["recuper"]);
}

#[test]
fn bad_input_or_request_leaves_no_output() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let good = write(&tmp.path().join("a.pdf"), &doc("A", 1));
    let bad = tmp.path().join("b.pdf");
    fs::write(&bad, b"%PDF-1.7\nbasura").unwrap();

    let error = exec(&q, &Operation::Merge, &[input(&good), input(&bad)]).unwrap_err();
    assert_eq!(error.code, ErrorCode::CorruptPdf);

    let missing = input(&tmp.path().join("no.pdf"));
    let target = OutputTarget::NextToInput;
    let error = run(&q, &extract("1"), &[missing], &target, &ctx()).unwrap_err();
    assert_eq!(error.code, ErrorCode::Io);

    let error = exec(&q, &extract("9"), &[input(&good)]).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);

    let only_blank = Operation::Organize {
        items: vec![blank(100.0, 100.0)],
    };
    let error = exec(&q, &only_blank, &[]).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);

    assert_eq!(listing(tmp.path()), ["a.pdf", "b.pdf"]);
}

#[test]
fn existing_outputs_are_never_overwritten() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &doc("A", 2));
    let taken = tmp.path().join("a-extraido.pdf");
    fs::write(&taken, b"del usuario").unwrap();

    let out = exec(&q, &extract("2"), &[input(&a)]).unwrap();

    assert_eq!(name(output(&out)), "a-extraido (2).pdf");
    assert_eq!(texts(output(&out)), ["A2"]);
    assert_eq!(fs::read(taken).unwrap(), b"del usuario");
}

#[test]
fn difficult_paths_and_another_folder() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    // Más de 260 caracteres, con acentos, japonés, paréntesis, `@` y `-`.
    let deep = tmp
        .path()
        .join(format!("@ñandú (1) 日本語 {}", "x".repeat(100)))
        .join(format!("-otra {}", "y".repeat(150)));
    fs::create_dir_all(&deep).unwrap();
    let short = write(&tmp.path().join("corto.pdf"), &doc("A", 1));
    let a = deep.join("-@informe é.pdf");
    fs::copy(&short, &a).unwrap();
    let b = deep.join("--empty.pdf");
    fs::copy(&short, &b).unwrap();
    let folder = tmp.path().join("salida ü");
    fs::create_dir(&folder).unwrap();

    let next = exec(&q, &Operation::Merge, &[input(&a), input(&b)]).unwrap();
    assert_eq!(output(&next), deep.join("-@informe é-unido.pdf"));
    assert!(fs::metadata(output(&next)).unwrap().len() > 0);

    let target = OutputTarget::Folder(folder.clone());
    let out = run(&q, &extract("1"), &[input(&a)], &target, &ctx()).unwrap();
    assert_eq!(output(&out), folder.join("-@informe é-extraido.pdf"));
    assert_eq!(texts(output(&out)), ["A1"]);
}

#[test]
fn cancelled_before_starting_leaves_no_output() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &doc("A", 2));
    let cancel = CancelToken::new();
    cancel.cancel();
    let ctx = JobCtx::for_test(cancel);

    let target = OutputTarget::NextToInput;
    let error = run(&q, &extract("1"), &[input(&a)], &target, &ctx).unwrap_err();

    assert_eq!(error.code, ErrorCode::Cancelled);
    assert_eq!(listing(tmp.path()), ["a.pdf"]);
}

#[test]
fn splitting_three_hundred_pages_can_be_cancelled() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &doc("A", 300));
    let cancel = CancelToken::new();
    let remote = cancel.clone();
    let canceller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(700));
        remote.cancel();
    });
    let ctx = JobCtx::for_test(cancel);
    let start = Instant::now();

    let target = OutputTarget::NextToInput;
    let error = run(&q, &split_each(), &[input(&a)], &target, &ctx).unwrap_err();

    canceller.join().unwrap();
    assert_eq!(error.code, ErrorCode::Cancelled);
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(listing(tmp.path()), ["a.pdf"]);
}

// --- Lo que no debe salir de las páginas quitadas ----------------------------------------------

/// Extrae la página 2 con el documento como principal y, junto a otro, con `--empty`.
fn second_page_both_ways(qpdf: &Qpdf, a: &Path, b: &Path) -> [JobOutcome; 2] {
    let combined = Operation::Organize {
        items: vec![item(0, 2, 0), item(1, 1, 0)],
    };
    [
        exec(qpdf, &extract("2"), &[input(a)]).unwrap(),
        exec(qpdf, &combined, &[input(a), input(b)]).unwrap(),
    ]
}

#[test]
fn xobjects_of_removed_pages_do_not_travel() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            all_xobjects: true,
            ..doc("A", 3)
        },
    );
    let b = write(&tmp.path().join("b.pdf"), &doc("B", 1));

    for out in second_page_both_ways(&q, &a, &b) {
        let all = everything(output(&out));
        assert!(all.contains("XO-A2"));
        assert!(!all.contains("XO-A1") && !all.contains("XO-A3"));
    }
}

#[test]
fn type3_fonts_keep_page_resources_and_say_so() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            type3: true,
            ..doc("A", 3)
        },
    );
    let plain = write(&tmp.path().join("p.pdf"), &doc("P", 3));
    let b = write(&tmp.path().join("b.pdf"), &doc("B", 1));

    for out in second_page_both_ways(&q, &a, &b) {
        let all = everything(output(&out));
        assert!(all.contains("T3IM-A2"), "el glifo perdió su imagen");
        assert_notices(&out, &["imágenes o contenido"]);
    }
    // Una copia completa no omite nada: ni poda ni aviso.
    let rotate = Operation::Rotate {
        rotations: [(1, 90)].into(),
    };
    assert_notices(&exec(&q, &rotate, &[input(&a)]).unwrap(), &[]);
    // Sin Type 3 sigue todo igual: se poda y no hay aviso.
    let out = exec(&q, &extract("2"), &[input(&plain)]).unwrap();
    assert_notices(&out, &[]);
}

#[test]
fn tagging_of_removed_pages_does_not_travel() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            tagged: true,
            ..doc("A", 3)
        },
    );
    let b = write(&tmp.path().join("b.pdf"), &doc("B", 1));

    for out in second_page_both_ways(&q, &a, &b) {
        let all = everything(output(&out));
        for gone in ["ALT-A1", "REAL-A1", "MCR-A1", "ALT-A3", "StructTreeRoot"] {
            assert!(!all.contains(gone), "sigue dentro: {gone}");
        }
        assert_notices(&out, &["accesibilidad"]);
    }
}

#[test]
fn full_copies_keep_the_tagging() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            tagged: true,
            ..doc("A", 2)
        },
    );
    let rotate = Operation::Rotate {
        rotations: [(1, 90)].into(),
    };
    let reorder = Operation::Organize {
        items: vec![item(0, 2, 0), item(0, 1, 0)],
    };

    for op in [rotate, reorder] {
        let out = exec(&q, &op, &[input(&a)]).unwrap();
        let all = everything(output(&out));
        for kept in ["ALT-A1", "ALT-A2", "StructTreeRoot"] {
            assert!(all.contains(kept), "se perdió {kept}");
        }
        assert_notices(&out, &[]);
    }
}

#[test]
fn omitting_pages_names_only_what_the_source_has() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let words = ["marcadores", "adjuntos", "formularios", "comentarios"];
    let cases: [(Spec<'_>, &[&str]); 6] = [
        (doc("A", 2), &[]),
        (
            Spec {
                bookmark: true,
                ..doc("A", 2)
            },
            &["marcadores"],
        ),
        (
            Spec {
                attachment: true,
                ..doc("A", 2)
            },
            &["adjuntos"],
        ),
        (
            Spec {
                field: Some("Ana"),
                ..doc("A", 2)
            },
            &["formularios"],
        ),
        (
            Spec {
                note: Some("nota"),
                ..doc("A", 2)
            },
            &["comentarios"],
        ),
        (
            Spec {
                bookmark: true,
                attachment: true,
                field: Some("Ana"),
                note: Some("nota"),
                ..doc("A", 2)
            },
            &words,
        ),
    ];
    for (i, (spec, expected)) in cases.iter().enumerate() {
        let a = write(&tmp.path().join(format!("{i}.pdf")), spec);
        let out = exec(&q, &extract("2"), &[input(&a)]).unwrap();
        assert_eq!(out.notices.len(), usize::from(!expected.is_empty()));
        for word in words {
            let said = out.notices.iter().any(|n| n.contains(word));
            assert_eq!(said, expected.contains(&word), "{word}: {:?}", out.notices);
        }
        // Con todas las páginas no hay nada que avisar.
        let full = exec(&q, &extract("1-2"), &[input(&a)]).unwrap();
        assert_notices(&full, &[]);
    }
}

#[test]
fn omitting_pages_while_combining_does_not_name_what_is_dropped() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            bookmark: true,
            attachment: true,
            field: Some("Ana"),
            note: Some("nota"),
            ..doc("A", 2)
        },
    );
    let b = write(&tmp.path().join("b.pdf"), &doc("B", 1));
    let op = Operation::Organize {
        items: vec![item(0, 2, 0), item(1, 1, 0)],
    };

    let out = exec(&q, &op, &[input(&a), input(&b)]).unwrap();

    assert_notices(
        &out,
        &["los marcadores", "los archivos adjuntos", "pueden incluir"],
    );
    let travels = out
        .notices
        .iter()
        .find(|n| n.contains("pueden incluir"))
        .unwrap();
    assert!(travels.contains("formularios y comentarios"), "{travels}");
    assert!(!travels.contains("marcadores") && !travels.contains("adjuntos"));
}

#[test]
fn combining_says_that_document_data_and_tagging_are_lost() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            tagged: true,
            title: Some("TITULO-A"),
            ..doc("A", 1)
        },
    );
    let b = write(&tmp.path().join("b.pdf"), &doc("B", 1));

    let out = exec(&q, &Operation::Merge, &[input(&a), input(&b)]).unwrap();

    let all = everything(output(&out));
    assert!(!all.contains("TITULO-A") && !all.contains("StructTreeRoot"));
    assert_notices(&out, &["título", "accesibilidad"]);
}

// --- Qué archivo falló -------------------------------------------------------------------------

#[test]
fn errors_say_which_file_of_the_list_without_its_path() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let good = write(&tmp.path().join("bueno.pdf"), &doc("A", 1));
    let bad = tmp.path().join("secreto-roto.pdf");
    fs::write(&bad, b"%PDF-1.7 basura").unwrap();
    let locked_pdf = encrypt(&q, &good, "secreto-clave.pdf", "clave");
    let gone = tmp.path().join("secreto-ausente.pdf");
    let target = OutputTarget::NextToInput;

    for (third, code, expected) in [
        (&bad, ErrorCode::CorruptPdf, "Es el archivo 3 de la lista."),
        (
            &locked_pdf,
            ErrorCode::Password,
            "Es el archivo 3 de la lista.",
        ),
        (
            &gone,
            ErrorCode::Io,
            "No se encuentra el archivo 3 de la lista.",
        ),
    ] {
        let inputs = [input(&good), input(&good), input(third)];
        let error = run(&q, &Operation::Merge, &inputs, &target, &ctx()).unwrap_err();
        assert_eq!(error.code, code);
        assert!(error.user_detail, "{error:?}");
        assert_eq!(error.detail.as_deref(), Some(expected));
        assert!(!format!("{error:?}").contains("secreto"), "{error:?}");
    }
}

// --- Informes de qpdf que no son JSON ----------------------------------------------------------

/// Marca que se cambia por un número que qpdf copia tal cual a su informe, que deja de ser JSON.
/// Miden lo mismo, así no se mueve la tabla de referencias.
const MARK: i64 = 12345;

/// Aplica `change` al PDF y cambia cada [`MARK`] que deje escrita.
fn with_bad_real(path: &Path, change: impl FnOnce(&mut Document)) {
    let mut d = Document::load(path).unwrap();
    change(&mut d);
    d.save(path).unwrap();
    let mut bytes = fs::read(path).unwrap();
    let mut found = 0;
    for i in 0..bytes.len().saturating_sub(4) {
        if &bytes[i..i + 5] == b"12345" {
            bytes[i..i + 5].copy_from_slice(b"+00.5");
            found += 1;
        }
    }
    assert!(found > 0);
    fs::write(path, bytes).unwrap();
}

#[test]
fn an_unreadable_object_report_falls_back_to_conservative_mode() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("a.pdf"), &doc("A", 3));
    with_bad_real(&a, |d| {
        let page = d.get_pages()[&1];
        d.get_object_mut(page)
            .and_then(Object::as_dict_mut)
            .unwrap()
            .set("SPReal", MARK);
    });

    let out = exec(&q, &extract("2"), &[input(&a)]).unwrap();

    assert_eq!(texts(output(&out)), ["A2"]);
    assert_notices(&out, &["comentarios", "puede conservar"]);
}

#[test]
fn unreadable_bookmarks_and_catalog_do_not_stop_a_merge() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let a = write(
        &tmp.path().join("a.pdf"),
        &Spec {
            bookmark: true,
            ..doc("A", 1)
        },
    );
    with_bad_real(&a, |d| {
        for object in d.objects.values_mut() {
            let Ok(dict) = object.as_dict_mut() else {
                continue;
            };
            let Ok(page) = dict.get(b"Dest").and_then(Object::as_array) else {
                continue;
            };
            let page = page[0].clone();
            dict.set(
                "Dest",
                vec![page, "XYZ".into(), MARK.into(), MARK.into(), Object::Null],
            );
        }
        d.catalog_mut().unwrap().set("SPReal", MARK);
    });
    let b = write(&tmp.path().join("b.pdf"), &doc("B", 1));

    let out = exec(&q, &Operation::Merge, &[input(&a), input(&b)]).unwrap();

    assert_eq!(texts(output(&out)), ["A1", "B1"]);
    // Lo que no se puede leer se da por presente.
    for word in ["marcadores", "XFA", "capas", "accesibilidad"] {
        assert!(
            out.notices.iter().any(|n| n.contains(word)),
            "falta «{word}» en {:?}",
            out.notices
        );
    }
}

#[test]
fn combining_warns_about_xfa_scripts_and_named_destinations() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let b = write(&tmp.path().join("b.pdf"), &doc("B", 1));
    // Con `/AcroForm` y `/Names` como objetos aparte y como diccionarios directos.
    for (n, indirect) in [false, true].into_iter().enumerate() {
        let a = write(&tmp.path().join(format!("a{n}.pdf")), &doc("A", 1));
        let mut d = Document::load(&a).unwrap();
        let script = d.add_object(dictionary! {
            "S" => "JavaScript", "JS" => Object::string_literal("1"),
        });
        let page = d.get_pages()[&1];
        let form = dictionary! {
            "Fields" => Vec::<Object>::new(), "XFA" => Object::string_literal("<xdp/>"),
        };
        let names = dictionary! {
            "JavaScript" => dictionary! {
                "Names" => vec![Object::string_literal("s"), script.into()],
            },
            "Dests" => dictionary! {
                "Names" => vec![
                    Object::string_literal("fin"),
                    Object::Array(vec![page.into(), "Fit".into()]),
                ],
            },
        };
        let (form, names): (Object, Object) = if indirect {
            (d.add_object(form).into(), d.add_object(names).into())
        } else {
            (form.into(), names.into())
        };
        let catalog = d.catalog_mut().unwrap();
        catalog.set("AcroForm", form);
        catalog.set("Names", names);
        d.save(&a).unwrap();

        let out = exec(&q, &Operation::Merge, &[input(&a), input(&b)]).unwrap();
        assert_notices(&out, &["XFA", "JavaScript", "destinos con nombre"]);

        // Con un solo documento se conservan: sin avisos.
        let full = exec(&q, &extract("1"), &[input(&a)]).unwrap();
        assert_notices(&full, &[]);
    }
}

// --- PDF/A -------------------------------------------------------------------------------------

const PDFA_XMP: &str = "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\n   <pdfaid:part>2</pdfaid:part>\n   <pdfaid:conformance>B</pdfaid:conformance>\n  </rdf:Description>\n  <rdf:Description rdf:about=\"\" xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\">\n   <pdf:Producer>Productor de prueba</pdf:Producer>\n  </rdf:Description>\n </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>";

/// `plain` con un XMP que dice cumplir PDF/A-2b (no hace falta que lo cumpla).
fn claiming_pdfa(plain: &Path, name: &str) -> PathBuf {
    let mut d = Document::load(plain).unwrap();
    let xmp = d.add_object(Stream::new(
        dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
        PDFA_XMP.as_bytes().to_vec(),
    ));
    d.catalog_mut().unwrap().set("Metadata", xmp);
    let out = plain.with_file_name(name);
    d.save(&out).unwrap();
    out
}

/// El XMP del catálogo de `path` (si está cifrado, de una copia descifrada con qpdf).
fn catalog_xmp(qpdf: &Qpdf, path: &Path, password: Option<&str>) -> String {
    let plain = tempfile::tempdir().unwrap();
    let readable = match password {
        Some(p) => {
            let out = plain.path().join("descifrado.pdf");
            let args = [
                format!("--password={p}"),
                "--decrypt".to_owned(),
                path.to_str().unwrap().to_owned(),
                out.to_str().unwrap().to_owned(),
            ];
            qpdf.run(&args, &ctx()).unwrap();
            out
        }
        None => path.to_path_buf(),
    };
    let d = Document::load(&readable).unwrap();
    let id = d
        .catalog()
        .unwrap()
        .get(b"Metadata")
        .unwrap()
        .as_reference()
        .unwrap();
    let stream = d.get_object(id).unwrap().as_stream().unwrap();
    let data = stream
        .decompressed_content()
        .unwrap_or_else(|_| stream.content.clone());
    String::from_utf8(data).unwrap()
}

#[test]
fn pdfa_copies_drop_the_claim_and_say_so() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let plain = write(&tmp.path().join("plano.pdf"), &doc("A", 3));
    let a = claiming_pdfa(&plain, "a.pdf");
    let rotate = Operation::Rotate {
        rotations: [(1, 90)].into(),
    };

    for op in [rotate, extract("2-3")] {
        let out = exec(&q, &op, &[input(&a)]).unwrap();

        let xmp = catalog_xmp(&q, output(&out), None);
        assert!(!xmp.contains("pdfaid:part"), "{xmp}");
        assert!(!xmp.contains("pdfaid:conformance"), "{xmp}");
        assert!(xmp.contains("Productor de prueba"), "{xmp}");
        assert!(xmp.contains("<?xpacket end"), "{xmp}");
        assert_notices(&out, &["«PDF a PDF/A»"]);
        fs::remove_file(output(&out)).unwrap();
    }

    // Cada parte de una división.
    let out = exec(&q, &split_each(), &[input(&a)]).unwrap();
    let unpacked = tempfile::tempdir().unwrap();
    for part in unzip(output(&out), unpacked.path()) {
        assert!(
            !catalog_xmp(&q, &part, None).contains("pdfaid:"),
            "{part:?}"
        );
    }
    assert_notices(&out, &["«PDF a PDF/A»"]);

    // Sin la marca no se avisa.
    let out = exec(&q, &extract("1"), &[input(&plain)]).unwrap();
    assert_notices(&out, &[]);
}

#[test]
fn protected_pdfa_copy_drops_the_claim_and_keeps_the_password() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let plain = write(&tmp.path().join("plano.pdf"), &doc("A", 2));
    let claimed = claiming_pdfa(&plain, "marcado.pdf");
    let a = encrypt(&q, &claimed, "a.pdf", "secreto");

    let out = exec(&q, &extract("2"), &[locked(&a, "secreto")]).unwrap();

    let copy = output(&out);
    {
        let _guard = pdfium_lock();
        let service = sp_pdf::test_service();
        assert_eq!(
            service.open(copy, None).unwrap_err().code,
            ErrorCode::Password
        );
    }
    assert_eq!(texts_with(copy, "secreto"), ["A2"]);
    let xmp = catalog_xmp(&q, copy, Some("secreto"));
    assert!(!xmp.contains("pdfaid:"), "{xmp}");
    assert!(xmp.contains("Productor de prueba"), "{xmp}");
    assert_notices(&out, &["«PDF a PDF/A»"]);
}

fn texts_with(path: &Path, password: &str) -> Vec<String> {
    pages(path, Some(password))
        .into_iter()
        .map(|p| p.text)
        .collect()
}
