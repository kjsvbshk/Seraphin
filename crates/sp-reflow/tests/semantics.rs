//! Semántica de documento: casos sintéticos + corpus `docs/examples` (páginas desde 0, ruling P8).
#![allow(clippy::unwrap_used)]

use sp_examples::Role;
use std::path::PathBuf;

use sp_core::ErrorCode;
use sp_pdf::{Glyph, PageContent, Rect, Rgba, test_service};
use sp_reflow::{DocItem, DocumentAnalyzer, PageMode, ShapeKind, analyze_document};

// ---------- utilidades sintéticas ----------

#[derive(Clone, Copy)]
struct Style {
    font: &'static str,
    size: f32,
    bold: bool,
}

const BODY: Style = Style {
    font: "TimesNewRomanPSMT",
    size: 12.0,
    bold: false,
};
const BOLD: Style = Style {
    font: "TimesNewRomanPS-BoldMT",
    size: 12.0,
    bold: true,
};
const MONO: Style = Style {
    font: "CourierNewPSMT",
    size: 9.0,
    bold: false,
};

/// Glifos de `text` desde `x0` (ancho 0,5 × size; espacio = hueco de 0,3 × size).
fn text_at(text: &str, x0: f32, baseline: f32, st: Style) -> Vec<Glyph> {
    let size = st.size;
    let w = 0.5 * size;
    let mut x = x0;
    let mut out = Vec::new();
    for ch in text.chars() {
        if ch == ' ' {
            x += 0.3 * size;
            continue;
        }
        out.push(Glyph {
            ch,
            bbox: Rect {
                x0: x,
                y0: baseline - 0.8 * size,
                x1: x + w,
                y1: baseline + 0.2 * size,
            },
            baseline,
            font: st.font.into(),
            size,
            bold: st.bold,
            italic: false,
            color: Rgba(0, 0, 0, 255),
            rotation_deg: 0.0,
        });
        x += w;
    }
    out
}

fn page(glyphs: Vec<Glyph>) -> PageContent {
    PageContent {
        width: 612.0,
        height: 792.0,
        glyphs,
        ..PageContent::default()
    }
}

fn texts(items: &[DocItem]) -> Vec<String> {
    items.iter().map(DocItem::text).collect()
}

fn paragraphs(items: &[DocItem]) -> Vec<String> {
    items
        .iter()
        .filter(|i| matches!(i, DocItem::Paragraph(_)))
        .map(DocItem::text)
        .collect()
}

/// Una línea de prosa de ~420 pt de ancho a partir de `words`.
const FULL: &str = "alfa beta gama delta épsilon zeta eta theta iota kappa lambda mu";

// ---------- sintéticos ----------

#[test]
fn repeated_header_and_page_numbers_are_removed() {
    let pages: Vec<PageContent> = (0..4)
        .map(|i| {
            let mut g = text_at("Informe anual de seguridad", 72.0, 40.0, BODY);
            g.extend(text_at(&format!("{}", i + 7), 300.0, 760.0, BODY));
            g.extend(text_at(
                &format!("Contenido propio {i}."),
                72.0,
                200.0,
                BODY,
            ));
            page(g)
        })
        .collect();
    let items = analyze_document(&pages).unwrap();
    let all = texts(&items).join(" | ");
    assert!(!all.contains("Informe anual"), "{all}");
    assert!(
        !paragraphs(&items)
            .iter()
            .any(|p| p.chars().all(|c| c.is_ascii_digit())),
        "{all}"
    );
    assert_eq!(
        paragraphs(&items)
            .iter()
            .filter(|p| p.starts_with("Contenido propio"))
            .count(),
        4
    );
}

#[test]
fn single_page_keeps_its_top_line() {
    // En una sola página nada se «repite»: el nombre arriba de un CV no es una cabecera.
    let mut g = text_at("Nombre Apellido", 72.0, 40.0, BODY);
    g.extend(text_at("Resumen del perfil.", 72.0, 200.0, BODY));
    let items = analyze_document(&[page(g)]).unwrap();
    assert!(texts(&items).iter().any(|t| t == "Nombre Apellido"));
}

#[test]
fn line_break_hyphen_is_removed() {
    let mut g = text_at(&format!("{FULL} pala-"), 72.0, 100.0, BODY);
    g.extend(text_at("bra final del texto.", 72.0, 114.0, BODY));
    let items = analyze_document(&[page(g)]).unwrap();
    let p = paragraphs(&items);
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(p[0].contains("palabra final"), "{p:?}");
}

#[test]
fn paragraph_continuing_on_next_page_is_joined() {
    let mut a = text_at(&format!("Inicio {FULL}"), 72.0, 600.0, BODY);
    a.extend(text_at(FULL, 72.0, 614.0, BODY));
    a.extend(text_at(&format!("{FULL} que"), 72.0, 628.0, BODY));
    let mut b = text_at("sigue en la otra página y termina.", 72.0, 100.0, BODY);
    b.extend(text_at("Otro párrafo distinto.", 72.0, 300.0, BODY));
    let items = analyze_document(&[page(a), page(b)]).unwrap();
    let p = paragraphs(&items);
    assert_eq!(p.len(), 2, "{p:?}");
    assert!(
        p[0].ends_with("que sigue en la otra página y termina."),
        "{p:?}"
    );
    assert!(!items.iter().any(|i| matches!(i, DocItem::PageBreak)));
}

#[test]
fn short_page_ends_with_page_break() {
    let a = text_at("Portada.", 72.0, 100.0, BODY);
    let b = text_at("Texto de la segunda página.", 72.0, 100.0, BODY);
    let items = analyze_document(&[page(a), page(b)]).unwrap();
    assert!(
        matches!(items[1], DocItem::PageBreak),
        "{:?}",
        texts(&items)
    );
}

#[test]
fn headings_by_size_rank_into_levels() {
    let big = Style { size: 24.0, ..BOLD };
    let mid = Style { size: 16.0, ..BOLD };
    let mut g = text_at("Capítulo uno", 72.0, 80.0, big);
    g.extend(text_at("Sección", 72.0, 140.0, mid));
    for i in 0..4 {
        g.extend(text_at(
            &format!("{FULL}."),
            72.0,
            200.0 + 14.0 * i as f32,
            BODY,
        ));
    }
    let items = analyze_document(&[page(g)]).unwrap();
    let heads: Vec<(u8, String)> = items
        .iter()
        .filter_map(|i| match i {
            DocItem::Heading { level, block } => Some((*level, block.text())),
            _ => None,
        })
        .collect();
    assert_eq!(
        heads,
        [(1, "Capítulo uno".to_string()), (2, "Sección".to_string())]
    );
}

#[test]
fn bold_body_size_heading_is_split_from_double_spaced_paragraph() {
    // APA a doble espacio: el título en negrita del tamaño del cuerpo cae al paso de línea
    // típico y `blocks` lo funde con el párrafo (nota del controlador).
    let mut g = text_at("Planteamiento del problema", 72.0, 100.0, BOLD);
    for i in 1..6 {
        g.extend(text_at(FULL, 72.0, 100.0 + 27.6 * i as f32, BODY));
    }
    g.extend(text_at("fin.", 72.0, 100.0 + 27.6 * 6.0, BODY));
    let items = analyze_document(&[page(g)]).unwrap();
    // Sin títulos por tamaño, el de negrita del cuerpo es el primer nivel (ronda 1, punto 4).
    assert!(
        matches!(&items[0], DocItem::Heading { level: 1, block } if block.text() == "Planteamiento del problema"),
        "{:?}",
        texts(&items)
    );
    assert!(matches!(items[1], DocItem::Paragraph(_)));
}

#[test]
fn indented_first_line_starts_a_new_paragraph() {
    let mut g = Vec::new();
    let mut y = 100.0;
    for _ in 0..2 {
        g.extend(text_at(FULL, 108.0, y, BODY));
        g.extend(text_at(FULL, 72.0, y + 14.0, BODY));
        g.extend(text_at("cierre.", 72.0, y + 28.0, BODY));
        y += 42.0;
    }
    let items = analyze_document(&[page(g)]).unwrap();
    assert_eq!(paragraphs(&items).len(), 2, "{:?}", texts(&items));
}

#[test]
fn symbol_bullets_far_from_their_text_make_list_items() {
    // Viñeta U+F0B7 de SymbolMT 14 pt después de su caja (más de 1 em: `blocks` la separa).
    let sym = Style {
        font: "SymbolMT",
        size: 12.0,
        bold: false,
    };
    let small = Style { size: 10.0, ..BODY };
    let mut g = Vec::new();
    for i in 0..3 {
        let y = 100.0 + 30.0 * i as f32;
        g.extend(text_at("\u{F0B7}", 72.0, y, sym));
        g.extend(text_at(
            &format!("Elemento {i} de la lista"),
            92.0,
            y,
            small,
        ));
    }
    let items = analyze_document(&[page(g)]).unwrap();
    let list: Vec<(bool, u8, String)> = items
        .iter()
        .filter_map(|i| match i {
            DocItem::ListItem {
                ordered,
                level,
                block,
                ..
            } => Some((*ordered, *level, block.text())),
            _ => None,
        })
        .collect();
    assert_eq!(list.len(), 3, "{:?}", texts(&items));
    assert!(
        list.iter()
            .all(|(o, l, t)| !o && *l == 0 && t.starts_with("Elemento"))
    );
}

#[test]
fn numbered_items_are_ordered_list_items() {
    let mut g = Vec::new();
    for i in 1..=3 {
        g.extend(text_at(
            &format!("{i}. Paso número {i}"),
            72.0,
            100.0 + 20.0 * i as f32,
            BODY,
        ));
    }
    let items = analyze_document(&[page(g)]).unwrap();
    let n = items
        .iter()
        .filter(|i| matches!(i, DocItem::ListItem { ordered: true, block, .. } if block.text().starts_with("Paso")))
        .count();
    assert_eq!(n, 3, "{:?}", texts(&items));
}

#[test]
fn monospace_block_is_code_with_its_line_breaks() {
    let mut g = text_at("Texto normal de introducción.", 72.0, 100.0, BODY);
    for (i, l) in ["DB_HOST=localhost", "DB_PORT=5432", "DB_NAME=app"]
        .iter()
        .enumerate()
    {
        g.extend(text_at(l, 80.0, 140.0 + 11.0 * i as f32, MONO));
    }
    let items = analyze_document(&[page(g)]).unwrap();
    let code: Vec<String> = items
        .iter()
        .filter(|i| matches!(i, DocItem::Code(_)))
        .map(DocItem::text)
        .collect();
    assert_eq!(code, ["DB_HOST=localhost\nDB_PORT=5432\nDB_NAME=app"]);
}

#[test]
fn document_without_text_is_no_text() {
    let err = analyze_document(&[page(Vec::new())]).unwrap_err();
    assert_eq!(err.code, ErrorCode::NoText);
}

#[test]
fn analyzer_page_by_page_matches_slice_api() {
    let pages: Vec<PageContent> = (0..3)
        .map(|i| page(text_at(&format!("Página {i} completa."), 72.0, 100.0, BODY)))
        .collect();
    let mut an = DocumentAnalyzer::new();
    for p in pages.clone() {
        an.push_page(p);
    }
    let streamed = an.finish().unwrap();
    assert_eq!(streamed.layouts.len(), 3);
    assert_eq!(streamed.items, analyze_document(&pages).unwrap());
}

// ---------- corpus ----------

fn example(role: Role) -> PathBuf {
    sp_examples::get(role)
}

/// Analiza el documento página a página (como hará `ReflowEngine`, P24).
fn analyze(name: Role) -> Vec<DocItem> {
    let svc = test_service();
    let doc = svc.open(&example(name), None).unwrap();
    let mut an = DocumentAnalyzer::new();
    for i in 0..doc.page_count() {
        an.push_page(doc.extract_page(i).unwrap());
    }
    an.finish().unwrap().items
}

const TESIS: Role = Role::Thesis;
const MANUAL: Role = Role::Manual;

fn is_number_only(t: &str) -> bool {
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
}

#[test]
fn tesis_has_no_page_numbers_headings_and_images() {
    sp_examples::skip_unless!(Role::Thesis);
    let items = analyze(TESIS);
    let nums: Vec<String> = paragraphs(&items)
        .into_iter()
        .filter(|t| is_number_only(t))
        .collect();
    assert!(nums.is_empty(), "párrafos que son solo un número: {nums:?}");
    assert!(
        items
            .iter()
            .any(|i| matches!(i, DocItem::Heading { level: 1, .. }))
    );
    let images = items
        .iter()
        .filter(|i| matches!(i, DocItem::Image(_)))
        .count();
    assert!(images >= 15, "imágenes: {images}");
}

/// Termina sin puntuación de cierre de frase (ignorando comillas y paréntesis de cierre).
fn ends_open(t: &str) -> bool {
    let t = t.trim_end_matches(['”', '’', '"', '»', ')', ']', ' ']);
    !t.ends_with(['.', ':', ';', '?', '!', '…'])
}

fn starts_lower(t: &str) -> bool {
    t.chars().next().is_some_and(char::is_lowercase)
}

#[test]
fn tesis_paragraphs_are_well_joined() {
    sp_examples::skip_unless!(Role::Thesis);
    let items = analyze(TESIS);
    let paras: Vec<&DocItem> = items
        .iter()
        .filter(|i| matches!(i, DocItem::Paragraph(_)))
        .collect();
    let broken: Vec<(String, String)> = paras
        .windows(2)
        .filter(|w| ends_open(&w[0].text()) && starts_lower(&w[1].text()))
        .map(|w| (w[0].text(), w[1].text()))
        .collect();
    let share = broken.len() as f32 / paras.len().max(1) as f32;
    assert!(
        share < 0.05,
        "{} de {} párrafos mal unidos: {:?}",
        broken.len(),
        paras.len(),
        broken.iter().take(80).collect::<Vec<_>>()
    );
}

#[test]
fn manual_has_code_with_line_breaks_and_no_repeated_header() {
    sp_examples::skip_unless!(Role::Manual);
    let items = analyze(MANUAL);
    let code: Vec<String> = items
        .iter()
        .filter(|i| matches!(i, DocItem::Code(_)))
        .map(DocItem::text)
        .collect();
    assert!(!code.is_empty(), "sin bloques Code");
    assert!(code.iter().any(|c| c.contains('\n')));
    let header = texts(&items)
        .into_iter()
        .filter(|t| t.contains("MANUAL TÉCNICO — HAW NBA BETS"))
        .count();
    assert_eq!(header, 0, "la cabecera repetida sigue apareciendo");
    let nums = paragraphs(&items)
        .into_iter()
        .filter(|t| is_number_only(t))
        .count();
    assert_eq!(nums, 0);
}

#[test]
fn cvs_have_symbol_bullet_list_items() {
    sp_examples::skip_unless!(Role::Cv1, Role::Cv2);
    for name in [Role::Cv1, Role::Cv2] {
        let items = analyze(name);
        let list: Vec<String> = items
            .iter()
            .filter(|i| matches!(i, DocItem::ListItem { .. }))
            .map(DocItem::text)
            .collect();
        assert!(list.len() >= 3, "{name}: {} ListItem", list.len());
        // La viñeta no se queda en el texto del elemento (Task 8 la escribe como lista real).
        assert!(
            list.iter().all(|t| !t.starts_with(['•', '\u{F0B7}'])),
            "{name}: viñeta dentro del texto"
        );
        // Ningún párrafo suelto que sea solo una viñeta.
        assert!(
            !paragraphs(&items)
                .iter()
                .any(|t| t == "•" || t == "\u{F0B7}"),
            "{name}: viñeta huérfana"
        );
    }
}

// ---------- ronda 1 de correcciones ----------

fn all_text(items: &[DocItem]) -> String {
    texts(items).join(" ")
}

/// Párrafo de dos líneas: `first` (con relleno delante para que llene el ancho) y `second`.
fn two_lines(first: &str, second: &str) -> Vec<Glyph> {
    let mut g = text_at(&format!("{FULL} {first}"), 72.0, 100.0, BODY);
    g.extend(text_at(second, 72.0, 114.0, BODY));
    g
}

#[test]
fn url_hyphen_at_line_end_is_kept() {
    let g = two_lines(
        "https://scikit-",
        "learn.org/stable/index.html y más texto.",
    );
    let t = all_text(&analyze_document(&[page(g)]).unwrap());
    assert!(t.contains("https://scikit-learn.org/stable"), "{t}");
}

#[test]
fn compound_with_another_hyphen_is_kept() {
    let g = two_lines("modelos end-to-", "end con datos reales.");
    let t = all_text(&analyze_document(&[page(g)]).unwrap());
    assert!(t.contains("end-to-end con"), "{t}");
}

#[test]
fn hyphen_kept_when_compound_occurs_elsewhere_in_document() {
    let mut g = two_lines("(cita scikit-", "learn). Fin del párrafo.");
    g.extend(text_at(
        "Otra mención de scikit-learn en el texto.",
        72.0,
        300.0,
        BODY,
    ));
    let t = all_text(&analyze_document(&[page(g)]).unwrap());
    assert!(t.contains("(cita scikit-learn). Fin"), "{t}");
    assert!(!t.contains("scikitlearn"), "{t}");
}

#[test]
fn unicode_hyphen_u2010_is_never_stripped() {
    let g = two_lines("pala\u{2010}", "bra final.");
    let t = all_text(&analyze_document(&[page(g)]).unwrap());
    assert!(!t.contains("palabra"), "{t}");
}

#[test]
fn hyphen_across_pages_is_removed() {
    let mut a = text_at(&format!("Inicio {FULL}"), 72.0, 600.0, BODY);
    a.extend(text_at(FULL, 72.0, 614.0, BODY));
    a.extend(text_at(&format!("{FULL} conti-"), 72.0, 628.0, BODY));
    let b = text_at("nuación en la página siguiente.", 72.0, 100.0, BODY);
    let t = all_text(&analyze_document(&[page(a), page(b)]).unwrap());
    assert!(t.contains("continuación en la página"), "{t}");
}

#[test]
fn numbered_heading_keeps_its_number() {
    let big = Style { size: 16.0, ..BOLD };
    let mut g = text_at("1. Introducción", 72.0, 80.0, big);
    g.extend(text_at(&format!("{FULL}."), 72.0, 140.0, BODY));
    let items = analyze_document(&[page(g)]).unwrap();
    assert!(
        matches!(&items[0], DocItem::Heading { block, .. } if block.text() == "1. Introducción"),
        "{:?}",
        texts(&items)
    );
}

#[test]
fn bold_body_size_numbered_own_line_is_a_heading() {
    let mut g = text_at("1. Introducción", 72.0, 80.0, BOLD);
    g.extend(text_at(&format!("{FULL}."), 72.0, 140.0, BODY));
    let items = analyze_document(&[page(g)]).unwrap();
    assert!(
        matches!(&items[0], DocItem::Heading { block, .. } if block.text() == "1. Introducción"),
        "{:?}",
        texts(&items)
    );
}

#[test]
fn ordered_list_items_keep_their_original_marker() {
    let mut g = Vec::new();
    for (i, m) in ["6.", "7.", "a)"].iter().enumerate() {
        g.extend(text_at(
            &format!("{m} Paso siguiente"),
            72.0,
            100.0 + 20.0 * i as f32,
            BODY,
        ));
    }
    let items = analyze_document(&[page(g)]).unwrap();
    let markers: Vec<Option<String>> = items
        .iter()
        .filter_map(|i| match i {
            DocItem::ListItem { marker, block, .. } => {
                assert_eq!(block.text(), "Paso siguiente");
                Some(marker.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        markers,
        [Some("6.".into()), Some("7.".into()), Some("a)".into())]
    );
}

#[test]
fn bullet_list_items_have_no_marker_text() {
    let mut g = Vec::new();
    for i in 0..2 {
        g.extend(text_at("• Elemento", 72.0, 100.0 + 20.0 * i as f32, BODY));
    }
    let items = analyze_document(&[page(g)]).unwrap();
    assert!(!items.is_empty());
    assert!(items.iter().all(|i| matches!(
        i,
        DocItem::ListItem {
            ordered: false,
            marker: None,
            ..
        }
    )));
}

#[test]
fn structural_heading_size_is_level_one_and_rare_bigger_size_does_not_push_it_down() {
    // Portada (página 0) con un título enorme; cada capítulo en su página con 16 pt.
    let huge = Style { size: 28.0, ..BOLD };
    let chapter = Style { size: 16.0, ..BOLD };
    let mut pages = vec![page(text_at("Gran portada", 72.0, 300.0, huge))];
    for i in 1..=3 {
        let mut g = text_at(&format!("Capítulo {i}"), 72.0, 80.0, chapter);
        g.extend(text_at("Apartado en negrita", 72.0, 140.0, BOLD));
        g.extend(text_at(&format!("{FULL}."), 72.0, 200.0, BODY));
        pages.push(page(g));
    }
    let items = analyze_document(&pages).unwrap();
    let level_of = |t: &str| {
        items.iter().find_map(|i| match i {
            DocItem::Heading { level, block } if block.text() == t => Some(*level),
            _ => None,
        })
    };
    assert_eq!(level_of("Capítulo 2"), Some(1));
    assert_eq!(level_of("Gran portada"), Some(1));
    assert_eq!(level_of("Apartado en negrita"), Some(2));
}

#[test]
fn dash_at_start_of_wrapped_line_is_not_a_bullet() {
    // «- » al principio de una línea partida, tras una línea que llena el ancho sin cerrar frase.
    let g = two_lines("y", "- 5 grados de diferencia en la medida.");
    let items = analyze_document(&[page(g)]).unwrap();
    assert!(
        !items.iter().any(|i| matches!(i, DocItem::ListItem { .. })),
        "{:?}",
        texts(&items)
    );
}

#[test]
fn year_at_start_of_wrapped_line_is_not_a_numbered_item() {
    let g = two_lines("en el año", "23. Sin embargo, el mercado creció.");
    let items = analyze_document(&[page(g)]).unwrap();
    assert!(
        !items.iter().any(|i| matches!(i, DocItem::ListItem { .. })),
        "{:?}",
        texts(&items)
    );
}

#[test]
fn centred_line_inside_block_is_split_off() {
    let mut g = text_at(&format!("{FULL}."), 72.0, 100.0, BODY);
    g.extend(text_at("Tabla resumen", 210.0, 114.0, BODY));
    g.extend(text_at(&format!("{FULL}."), 72.0, 128.0, BODY));
    let items = analyze_document(&[page(g)]).unwrap();
    assert!(
        texts(&items).iter().any(|t| t == "Tabla resumen"),
        "{:?}",
        texts(&items)
    );
}

#[test]
fn bold_heading_in_the_middle_of_a_block_is_split_off() {
    let mut g = text_at(FULL, 72.0, 100.0, BODY);
    g.extend(text_at("fin del párrafo.", 72.0, 114.0, BODY));
    g.extend(text_at("Siguiente apartado", 72.0, 128.0, BOLD));
    g.extend(text_at(&format!("{FULL}."), 72.0, 142.0, BODY));
    let items = analyze_document(&[page(g)]).unwrap();
    assert!(
        items.iter().any(
            |i| matches!(i, DocItem::Heading { block, .. } if block.text() == "Siguiente apartado")
        ),
        "{:?}",
        texts(&items)
    );
}

#[test]
fn code_keeps_blank_lines_and_indentation() {
    // Avance monoespaciado = 0,5 × 9 = 4,5 pt; paso de línea 11 pt; un hueco de dos pasos.
    let mut g = text_at("def f():", 80.0, 140.0, MONO);
    g.extend(text_at("return 1", 98.0, 151.0, MONO));
    g.extend(text_at("x = f()", 80.0, 173.0, MONO));
    let items = analyze_document(&[page(g)]).unwrap();
    let code: Vec<String> = items
        .iter()
        .filter(|i| matches!(i, DocItem::Code(_)))
        .map(DocItem::text)
        .collect();
    assert_eq!(code, ["def f():\n    return 1\n\nx = f()"]);
}

#[test]
fn roman_page_numbers_are_removed() {
    let romans = ["i", "ii", "iii", "iv"];
    let pages: Vec<PageContent> = romans
        .iter()
        .map(|r| {
            let mut g = text_at(r, 300.0, 760.0, BODY);
            g.extend(text_at("Texto de la página.", 72.0, 200.0, BODY));
            page(g)
        })
        .collect();
    let items = analyze_document(&pages).unwrap();
    assert!(
        !texts(&items).iter().any(|t| romans.contains(&t.as_str())),
        "{:?}",
        texts(&items)
    );
}

#[test]
fn tesis_and_manual_keep_compound_and_url_hyphens() {
    sp_examples::skip_unless!(Role::Thesis, Role::Manual);
    let t = all_text(&analyze(TESIS));
    for want in [
        "scikit-learn)",
        "end-to-end",
        "https://scikit-learn.org/stable",
    ] {
        assert!(t.contains(want), "falta «{want}»");
    }
    for bad in ["scikitlearn", "endto-end", "https://scikit- learn"] {
        assert!(!t.contains(bad), "sobra «{bad}»");
    }
    let m = all_text(&analyze(MANUAL));
    assert!(
        m.contains("https://tesis-waun.onrender.com"),
        "URL del manual partida"
    );
}

#[test]
fn tesis_numbered_steps_keep_markers_across_pages() {
    sp_examples::skip_unless!(Role::Thesis);
    let items = analyze(TESIS);
    let markers: Vec<String> = items
        .iter()
        .filter_map(|i| match i {
            DocItem::ListItem {
                ordered: true,
                marker: Some(m),
                ..
            } => Some(m.clone()),
            _ => None,
        })
        .collect();
    let want: Vec<String> = (1..=11).map(|n| format!("{n}.")).collect();
    assert!(
        markers.windows(11).any(|w| w == want.as_slice()),
        "{markers:?}"
    );
}

#[test]
fn tesis_most_frequent_bold_heading_style_is_level_one() {
    sp_examples::skip_unless!(Role::Thesis);
    // Ronda 2: la clave de estilo es (tamaño, negrita); el estilo de título en negrita más
    // frecuente (los capítulos) es el nivel 1.
    let items = analyze(TESIS);
    let mut by_size: std::collections::HashMap<i32, Vec<u8>> = Default::default();
    let mut chapters = 0;
    let mut h1 = 0;
    for i in &items {
        if let DocItem::Heading { level, block } = i {
            let size = block.lines[0].words[0].spans[0].size;
            let bold = block
                .lines
                .iter()
                .flat_map(|l| &l.words)
                .flat_map(|w| &w.spans)
                .all(|s| s.bold);
            if bold {
                by_size
                    .entry((size * 2.0).round() as i32)
                    .or_default()
                    .push(*level);
            }
            if block.text().starts_with("Capítulo") {
                chapters += 1;
                assert_eq!(*level, 1, "{}", block.text());
            }
            h1 += usize::from(*level == 1);
        }
    }
    let (_, levels) = by_size.iter().max_by_key(|(_, v)| v.len()).unwrap();
    assert!(levels.iter().all(|&l| l == 1), "{levels:?}");
    assert!(
        chapters >= 5 && h1 >= chapters,
        "capítulos {chapters}, H1 {h1}"
    );
}

// ---------- ronda 2 de correcciones ----------

fn heading_level(items: &[DocItem], text: &str) -> Option<u8> {
    items.iter().find_map(|i| match i {
        DocItem::Heading { level, block } if block.text() == text => Some(*level),
        _ => None,
    })
}

#[test]
fn tesis_bold_and_regular_headings_of_the_same_size_get_different_levels() {
    sp_examples::skip_unless!(Role::Thesis);
    let items = analyze(TESIS);
    assert_eq!(heading_level(&items, "A.1 Introducción"), Some(1));
    let h1 = items
        .iter()
        .filter(|i| matches!(i, DocItem::Heading { level: 1, .. }))
        .count();
    assert!(h1 <= 50, "H1 {h1}");
}

#[test]
fn manual_section_headings_are_level_two() {
    sp_examples::skip_unless!(Role::Manual);
    let items = analyze(MANUAL);
    assert_eq!(heading_level(&items, "1.1. Propósito del manual"), Some(2));
}

#[test]
fn same_size_regular_heading_ranks_below_bold_one() {
    let chapter = Style { size: 16.0, ..BOLD };
    let section = Style { size: 16.0, ..BODY };
    let pages: Vec<PageContent> = (1..=3)
        .map(|i| {
            let mut g = text_at(&format!("Capítulo {i}"), 72.0, 80.0, chapter);
            g.extend(text_at(&format!("Sección {i}.1"), 72.0, 140.0, section));
            g.extend(text_at(&format!("{FULL}."), 72.0, 200.0, BODY));
            page(g)
        })
        .collect();
    // La página 0 no cuenta para lo estructural: se antepone una portada.
    let mut all = vec![page(text_at("Portada del documento.", 72.0, 300.0, BODY))];
    all.extend(pages);
    let items = analyze_document(&all).unwrap();
    assert_eq!(heading_level(&items, "Capítulo 2"), Some(1));
    assert_eq!(heading_level(&items, "Sección 2.1"), Some(2));
}

// ---------- Task 8, ronda 1: regiones lado a lado ----------

#[test]
fn side_by_side_sections_become_a_columns_item_with_their_own_lists() {
    let mut g = Vec::new();
    // Párrafo a todo el ancho arriba.
    for i in 0..3 {
        g.extend(text_at(FULL, 72.0, 100.0 + 14.0 * i as f32, BODY));
    }
    let head = Style { size: 14.0, ..BOLD };
    g.extend(text_at("Aptitudes", 72.0, 300.0, head));
    g.extend(text_at("Idiomas", 340.0, 300.0, head));
    for i in 0..3 {
        let y = 325.0 + 18.0 * i as f32;
        g.extend(text_at(
            &format!("• Aptitud número {i} bien larga"),
            72.0,
            y,
            BODY,
        ));
    }
    for i in 0..2 {
        let y = 325.0 + 18.0 * i as f32;
        g.extend(text_at(
            &format!("• Idioma número {i} hablado"),
            340.0,
            y,
            BODY,
        ));
    }
    let analysis = {
        let mut an = DocumentAnalyzer::new();
        an.push_page(page(g));
        an.finish().unwrap()
    };
    let items = &analysis.items;
    let cols = items
        .iter()
        .find_map(|i| match i {
            DocItem::Columns { cols, widths } => Some((cols, widths)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("sin Columns: {:?}", texts(items)));
    let (cols, widths) = cols;
    assert_eq!(cols.len(), 2);
    assert_eq!(widths.len(), 2);
    assert!(widths.iter().all(|w| *w > 100.0), "{widths:?}");
    let kinds = |c: &[DocItem]| -> Vec<&'static str> {
        c.iter()
            .map(|i| match i {
                DocItem::Heading { .. } => "H",
                DocItem::ListItem { .. } => "L",
                _ => "?",
            })
            .collect()
    };
    assert_eq!(kinds(&cols[0]), ["H", "L", "L", "L"]);
    assert_eq!(kinds(&cols[1]), ["H", "L", "L"]);
    assert!(cols[0][1].text().starts_with("Aptitud número 0"));
    assert!(cols[1][1].text().starts_with("Idioma número 0"));
    // El texto del elemento aplana las columnas en orden de lectura.
    let flat = items.last().unwrap().text();
    assert!(flat.starts_with("Aptitudes"), "{flat}");
    assert!(flat.contains("Idiomas"), "{flat}");
    // Cada elemento sabe de qué página viene.
    assert_eq!(analysis.item_pages, vec![0; items.len()]);
}

#[test]
fn tesis_and_manual_have_no_side_by_side_columns() {
    sp_examples::skip_unless!(Role::Thesis, Role::Manual);
    for name in [Role::Thesis, Role::Manual] {
        let items = analyze(name);
        let n = items
            .iter()
            .filter(|i| matches!(i, DocItem::Columns { .. }))
            .count();
        assert_eq!(n, 0, "{name}: {n} Columns");
    }
}

#[test]
fn cvs_side_by_side_band_is_one_columns_item() {
    sp_examples::skip_unless!(Role::Cv1, Role::Cv2);
    for name in [Role::Cv1, Role::Cv2] {
        let items = analyze(name);
        let cols: Vec<usize> = items
            .iter()
            .filter_map(|i| match i {
                DocItem::Columns { cols, .. } => Some(cols.len()),
                _ => None,
            })
            .collect();
        assert_eq!(cols, [2], "{name}");
    }
}

#[test]
fn finish_checked_stops_between_pages_when_the_check_fails() {
    let analyzer = || {
        let mut an = DocumentAnalyzer::new();
        for _ in 0..3 {
            an.push_page(page(text_at(FULL, 72.0, 100.0, BODY)));
        }
        an
    };
    let mut calls = 0;
    let err = analyzer()
        .finish_checked(|| {
            calls += 1;
            if calls < 2 {
                Ok(())
            } else {
                Err(sp_core::SpError::new(ErrorCode::Cancelled))
            }
        })
        .unwrap_err();
    assert_eq!((err.code, calls), (ErrorCode::Cancelled, 2));
    // Sin cortar, el resultado es el de `finish`.
    let checked = analyzer().finish_checked(|| Ok(())).unwrap();
    assert_eq!(
        texts(&checked.items),
        texts(&analyzer().finish().unwrap().items)
    );
}

// ---------- líneas «izquierda … derecha» (spec 2026-12-08 §6.7) ----------

/// Ancho de `text` con [`text_at`].
fn width(text: &str, st: Style) -> f32 {
    text.chars()
        .map(|c| if c == ' ' { 0.3 } else { 0.5 } * st.size)
        .sum()
}

/// `text` acabando en `x1`.
fn right_at(text: &str, x1: f32, baseline: f32, st: Style) -> Vec<Glyph> {
    text_at(text, x1 - width(text, st), baseline, st)
}

#[test]
fn left_and_right_parts_of_a_row_become_one_tabbed_item_in_reading_order() {
    let right = 72.0 + width(FULL, BODY);
    let mut g = text_at(FULL, 72.0, 150.0, BODY);
    g.extend(text_at("Cargo Senior", 72.0, 200.0, BOLD));
    g.extend(right_at("Nov 2025 – Sep 2026", right, 200.0, BODY));
    g.extend(text_at("Empresa SAS", 72.0, 214.0, BODY));
    g.extend(right_at("Bogota, Colombia", right, 214.0, BODY));
    g.extend(text_at(FULL, 72.0, 300.0, BODY));
    let items = analyze_document(&[page(g)]).unwrap();
    let tabbed: Vec<&DocItem> = items
        .iter()
        .filter(|i| matches!(i, DocItem::Tabbed { .. }))
        .collect();
    assert_eq!(tabbed.len(), 1, "{:?}", texts(&items));
    assert_eq!(
        tabbed[0].text(),
        "Cargo Senior Nov 2025 – Sep 2026\nEmpresa SAS Bogota, Colombia"
    );
    let DocItem::Tabbed { rows, right_edge } = tabbed[0] else {
        unreachable!()
    };
    assert_eq!(rows.len(), 2);
    assert!((right_edge - right).abs() < 1.0);
    // En su sitio: entre las dos líneas de prosa.
    let at = items
        .iter()
        .position(|i| matches!(i, DocItem::Tabbed { .. }))
        .unwrap();
    assert!(at > 0 && at < items.len() - 1, "{:?}", texts(&items));
}

#[test]
fn two_columns_of_prose_are_not_tabbed_rows() {
    let left = "alfa beta gama delta";
    let right_text = "uno dos tres cuatro cinco";
    let right = 72.0 + width(FULL, BODY);
    let mut g = text_at(FULL, 72.0, 120.0, BODY);
    for k in 0..5 {
        let y = 200.0 + 14.0 * k as f32;
        g.extend(text_at(left, 72.0, y, BODY));
        g.extend(right_at(right_text, right, y, BODY));
    }
    let items = analyze_document(&[page(g)]).unwrap();
    assert!(
        !items.iter().any(|i| matches!(i, DocItem::Tabbed { .. })),
        "{:?}",
        texts(&items)
    );
}

// ---------- filetes (spec 2026-12-08 §6.7) ----------

fn hline(x0: f32, x1: f32, y: f32) -> sp_pdf::PathObj {
    sp_pdf::PathObj {
        z: 0,
        bbox: Rect {
            x0,
            y0: y - 0.4,
            x1,
            y1: y + 0.4,
        },
        kind: sp_pdf::PathKind::Line,
        fill: None,
        stroke: Some(Rgba(0, 0, 0, 255)),
        stroke_width: 0.4,
        segments: Vec::new(),
    }
}

fn with_paths(glyphs: Vec<Glyph>, paths: Vec<sp_pdf::PathObj>) -> PageContent {
    PageContent {
        paths,
        ..page(glyphs)
    }
}

#[test]
fn a_full_width_rule_under_a_heading_follows_it() {
    let big = Style { size: 16.0, ..BOLD };
    let mut g = text_at("Resumen", 72.0, 100.0, big);
    g.extend(text_at(FULL, 72.0, 140.0, BODY));
    g.extend(text_at(FULL, 72.0, 154.0, BODY));
    let paths = vec![hline(72.0, 540.0, 108.0), hline(72.0, 540.0, 108.2)];
    let items = analyze_document(&[with_paths(g, paths)]).unwrap();
    let kinds: Vec<&str> = items
        .iter()
        .map(|i| match i {
            DocItem::Heading { .. } => "H",
            DocItem::Rule { .. } => "R",
            DocItem::Paragraph(_) => "P",
            _ => "?",
        })
        .collect();
    // Los dos trazos casi iguales (trazo + relleno fino) son un solo filete.
    assert_eq!(kinds, vec!["H", "R", "P"], "{:?}", texts(&items));
    let DocItem::Rule { x0, x1, y, .. } = items[1] else {
        unreachable!()
    };
    assert!((x0 - 72.0).abs() < 0.5 && (x1 - 540.0).abs() < 0.5 && (y - 108.0).abs() < 1.0);
}

#[test]
fn short_rules_and_table_borders_are_not_rules() {
    let mut g = Vec::new();
    for (r, y) in [211.0, 226.0, 241.0].into_iter().enumerate() {
        g.extend(text_at(&format!("f{r}"), 76.0, y, BODY));
        g.extend(text_at(&format!("{}", r * 10), 276.0, y, BODY));
        g.extend(text_at("x", 476.0, y, BODY));
    }
    let mut paths = Vec::new();
    for y in [200.0, 215.0, 230.0, 245.0] {
        paths.push(hline(72.0, 540.0, y));
    }
    for x in [72.0, 272.0, 472.0, 540.0] {
        paths.push(sp_pdf::PathObj {
            bbox: Rect {
                x0: x - 0.25,
                y0: 200.0,
                x1: x + 0.25,
                y1: 245.0,
            },
            ..hline(0.0, 0.0, 0.0)
        });
    }
    // Firma: raya corta (< 30 % del ancho de la página).
    paths.push(hline(72.0, 200.0, 400.0));
    // Prosa de sobra para que la página fluya (con la tabla dominando sería un formulario, que
    // conserva sus rayas de escritura).
    for i in 0..12 {
        g.extend(text_at(FULL, 72.0, 380.0 + 14.0 * i as f32, BODY));
    }
    let items = analyze_document(&[with_paths(g, paths)]).unwrap();
    assert!(
        items.iter().any(|i| matches!(i, DocItem::Table(_))),
        "{:?}",
        texts(&items)
    );
    assert!(
        !items.iter().any(|i| matches!(i, DocItem::Rule { .. })),
        "{:?}",
        texts(&items)
    );
}

// ---------- saltos de página (spec 2026-12-08 §6.7) ----------

#[test]
fn a_full_page_is_also_followed_by_a_page_break() {
    let mut a = text_at("Inicio.", 72.0, 100.0, BODY);
    a.extend(text_at("Final de la página completa.", 72.0, 700.0, BODY));
    let b = text_at("Otro tema en la segunda.", 72.0, 100.0, BODY);
    let items = analyze_document(&[page(a), page(b)]).unwrap();
    let at = items
        .iter()
        .position(|i| matches!(i, DocItem::PageBreak))
        .unwrap_or_else(|| panic!("{:?}", texts(&items)));
    assert_eq!(items[at + 1].text(), "Otro tema en la segunda.");
}

// ---------- modo de página (spec 2026-12-08 §6.6) ----------

fn vline(x: f32, y0: f32, y1: f32) -> sp_pdf::PathObj {
    sp_pdf::PathObj {
        bbox: Rect {
            x0: x - 0.4,
            y0,
            x1: x + 0.4,
            y1,
        },
        ..hline(0.0, 1.0, 0.0)
    }
}

/// Rejilla de `rows` filas de 20 pt y columnas en `xs`, desde `y0`, con «fXcY» en cada celda.
fn grid_page_parts(xs: &[f32], y0: f32, rows: usize) -> (Vec<Glyph>, Vec<sp_pdf::PathObj>) {
    let ys: Vec<f32> = (0..=rows).map(|r| y0 + 20.0 * r as f32).collect();
    let (x0, x1) = (xs[0], xs[xs.len() - 1]);
    let mut paths: Vec<sp_pdf::PathObj> = ys.iter().map(|&y| hline(x0, x1, y)).collect();
    paths.extend(xs.iter().map(|&x| vline(x, ys[0], ys[rows])));
    let mut g = Vec::new();
    for (r, y) in ys[..rows].iter().enumerate() {
        for (c, x) in xs[..xs.len() - 1].iter().enumerate() {
            g.extend(text_at(&format!("f{r}c{c}"), x + 4.0, y + 15.0, BODY));
        }
    }
    (g, paths)
}

fn modes(p: PageContent) -> (Vec<PageMode>, Vec<DocItem>) {
    let mut an = DocumentAnalyzer::new();
    an.push_page(p);
    let a = an.finish().unwrap();
    (a.page_modes, a.items)
}

#[test]
fn a_form_page_covered_by_a_grid_is_fixed_and_read_row_by_row() {
    // Cabecera: recuadro «Fecha» a la izquierda y el título a su derecha, en la misma fila.
    let (mut g, mut paths) = grid_page_parts(&[72.0, 200.0], 40.0, 1);
    g.extend(text_at("Formulario", 300.0, 55.0, BOLD));
    // Cuerpo: rejilla de 28 filas × 3 columnas (≈ 75 % del alto).
    let (bg, bp) = grid_page_parts(&[72.0, 250.0, 400.0, 540.0], 100.0, 28);
    g.extend(bg);
    paths.extend(bp);
    let (m, items) = modes(with_paths(g, paths));
    assert_eq!(m, vec![PageMode::Fixed]);
    assert!(
        matches!(&items[0], DocItem::Table(t) if t.cells[0].text == "f0c0"),
        "{:?}",
        texts(&items)
    );
    assert_eq!(items[1].text(), "Formulario", "{:?}", texts(&items));
    assert!(matches!(&items[2], DocItem::Table(t) if t.rows() == 28));
}

#[test]
fn prose_with_a_small_table_is_flow() {
    let mut g = Vec::new();
    for i in 0..18 {
        g.extend(text_at(FULL, 72.0, 100.0 + 14.0 * i as f32, BODY));
    }
    let (tg, tp) = grid_page_parts(&[72.0, 250.0, 400.0], 360.0, 2);
    g.extend(tg);
    for i in 0..18 {
        g.extend(text_at(FULL, 72.0, 430.0 + 14.0 * i as f32, BODY));
    }
    let (m, items) = modes(with_paths(g, tp));
    assert_eq!(m, vec![PageMode::Flow]);
    assert!(items.iter().any(|i| matches!(i, DocItem::Table(_))));
}

#[test]
fn side_by_side_text_without_a_grid_is_flow() {
    let mut g = Vec::new();
    for i in 0..30 {
        let y = 100.0 + 20.0 * i as f32;
        g.extend(text_at("Nombre:", 72.0, y, BODY));
        g.extend(text_at("Documento:", 300.0, y, BODY));
    }
    let (m, _) = modes(page(g));
    assert_eq!(m, vec![PageMode::Flow]);
}

#[test]
fn on_a_fixed_page_a_block_beside_fields_is_read_line_by_line() {
    let (mut g, paths) = grid_page_parts(&[72.0, 250.0, 400.0, 540.0], 250.0, 25);
    // Dos líneas a la izquierda, cada una con su campo a la derecha en la misma línea.
    g.extend(text_at("Declaro que el señor", 72.0, 100.0, BODY));
    g.extend(text_at("identificado con", 400.0, 100.0, BODY));
    g.extend(text_at("documento numero", 72.0, 114.0, BODY));
    g.extend(text_at("es mi pariente", 400.0, 114.0, BODY));
    let (m, items) = modes(with_paths(g, paths));
    assert_eq!(m, vec![PageMode::Fixed]);
    let t = texts(&items);
    assert_eq!(
        t[..4],
        [
            "Declaro que el señor",
            "identificado con",
            "documento numero",
            "es mi pariente"
        ],
        "{t:?}"
    );
}

#[test]
fn a_fixed_page_keeps_its_checkboxes_and_writing_lines() {
    let (mut g, mut paths) = grid_page_parts(&[72.0, 250.0, 400.0, 540.0], 250.0, 25);
    g.extend(text_at("Nombre:", 72.0, 100.0, BODY));
    // Raya de escritura corta a la derecha de «Nombre:» (no llega al 30 % del ancho).
    paths.push(hline(130.0, 250.0, 102.0));
    // Casilla: relleno blanco y trazo, dos caminos con la misma caja.
    let bx = Rect {
        x0: 300.0,
        y0: 90.0,
        x1: 312.0,
        y1: 102.0,
    };
    let round = |fill: Option<Rgba>, stroke: Option<Rgba>| sp_pdf::PathObj {
        bbox: bx,
        kind: sp_pdf::PathKind::RoundedRect,
        fill,
        stroke,
        ..hline(0.0, 1.0, 0.0)
    };
    paths.push(round(Some(Rgba(255, 255, 255, 255)), None));
    paths.push(round(None, Some(Rgba(0, 0, 0, 255))));
    let (m, items) = modes(with_paths(g, paths));
    assert_eq!(m, vec![PageMode::Fixed]);
    let shapes: Vec<&sp_reflow::Shape> = items
        .iter()
        .filter_map(|i| match i {
            DocItem::Shape(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(shapes.len(), 1, "{shapes:?}");
    assert_eq!(shapes[0].kind, ShapeKind::RoundRect);
    assert!(shapes[0].fill.is_none(), "el blanco no se pinta");
    assert!(shapes[0].stroke.is_some());
    let rules: Vec<f32> = items
        .iter()
        .filter_map(|i| match i {
            DocItem::Rule { x0, .. } => Some(*x0),
            _ => None,
        })
        .collect();
    assert_eq!(rules.len(), 1, "{:?}", texts(&items));
    assert!((rules[0] - 130.0).abs() < 1.0);
}

#[test]
fn a_rule_under_a_right_column_heading_follows_that_heading() {
    // Dos columnas: prosa a la izquierda; a la derecha un título con su filete debajo.
    let big = Style { size: 14.0, ..BOLD };
    let mut g = Vec::new();
    for i in 0..14 {
        g.extend(text_at(
            "alfa beta gama delta",
            72.0,
            100.0 + 14.0 * i as f32,
            BODY,
        ));
    }
    g.extend(text_at("Aptitudes", 340.0, 100.0, big));
    for i in 0..12 {
        g.extend(text_at(
            "zeta eta theta iota",
            340.0,
            128.0 + 14.0 * i as f32,
            BODY,
        ));
    }
    let items = analyze_document(&[with_paths(g, vec![hline(340.0, 540.0, 106.0)])]).unwrap();
    // Dentro de una región lado a lado, en su columna; si no, en el nivel de arriba.
    fn after_heading(list: &[DocItem]) -> bool {
        list.iter().enumerate().any(|(k, it)| match it {
            DocItem::Rule { .. } => k > 0 && all_text(&list[k - 1..k]).ends_with("Aptitudes"),
            DocItem::Columns { cols, .. } => cols.iter().any(|c| after_heading(c)),
            _ => false,
        })
    }
    assert!(after_heading(&items), "{:?}", texts(&items));
}
