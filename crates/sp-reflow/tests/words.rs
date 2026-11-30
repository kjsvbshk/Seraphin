//! Palabras, líneas y bloques: glifos sintéticos + corpus `docs/examples` (páginas desde 0).
#![allow(clippy::unwrap_used)]

use sp_examples::Role;
use std::path::PathBuf;

use sp_pdf::{Glyph, PageContent, Rect, Rgba, test_service};
use sp_reflow::{Align, Block, Line, Word, blocks, lines, words};

// ---------- utilidades ----------

const BLACK: Rgba = Rgba(0, 0, 0, 255);

/// Glifo sintético: caja de avance `[x0, x0 + w]`, vertical `[baseline - 0.8·size, baseline + 0.2·size]`.
fn glyph(ch: char, x0: f32, w: f32, baseline: f32, size: f32) -> Glyph {
    Glyph {
        ch,
        bbox: Rect {
            x0,
            y0: baseline - 0.8 * size,
            x1: x0 + w,
            y1: baseline + 0.2 * size,
        },
        baseline,
        font: "Carlito".into(),
        size,
        bold: false,
        italic: false,
        color: BLACK,
        rotation_deg: 0.0,
    }
}

/// Una tira de glifos de ancho `w`, con `gaps[i]` de hueco antes del glifo `i + 1`.
fn run(text: &str, x0: f32, w: f32, gaps: &[f32], baseline: f32, size: f32) -> Vec<Glyph> {
    let mut x = x0;
    text.chars()
        .enumerate()
        .map(|(i, ch)| {
            if i > 0 {
                x += gaps.get(i - 1).copied().unwrap_or(0.0);
            }
            let g = glyph(ch, x, w, baseline, size);
            x += w;
            g
        })
        .collect()
}

fn texts(ws: &[Word]) -> Vec<String> {
    ws.iter().map(|w| w.text.clone()).collect()
}

fn block_lines(b: &Block) -> Vec<String> {
    b.lines.iter().map(Line::text).collect()
}

fn example(role: Role) -> PathBuf {
    sp_examples::get(role)
}

const XLS: Role = Role::Spreadsheet;

fn page(name: Role, index: usize) -> PageContent {
    let svc = test_service();
    let doc = svc.open(&example(name), None).unwrap();
    doc.extract_page(index).unwrap()
}

// ---------- palabras ----------

#[test]
fn gap_above_quarter_of_size_splits_words() {
    // size 10: hueco de 3 pt = 0,30 × size.
    let gs = run("abcd", 0.0, 5.0, &[0.0, 3.0, 0.0], 100.0, 10.0);
    assert_eq!(texts(&words(&gs)), ["ab", "cd"]);
}

#[test]
fn gap_below_twelve_percent_of_size_keeps_one_word() {
    // hueco de 1,1 pt = 0,11 × size, aunque sea el mayor de la línea.
    let gs = run("abcd", 0.0, 5.0, &[0.0, 1.1, 0.0], 100.0, 10.0);
    assert_eq!(texts(&words(&gs)), ["abcd"]);
}

#[test]
fn gap_in_between_thresholds_is_decided_by_line_median() {
    // 0,18 × size en una línea compacta (mediana ≈ 0) → espacio.
    let tight = run("abcdef", 0.0, 5.0, &[0.0, 0.0, 1.8, 0.0, 0.0], 100.0, 10.0);
    assert_eq!(texts(&words(&tight)), ["abc", "def"]);

    // El mismo hueco en una línea con tracking (mediana 0,10 × size) → misma palabra.
    let tracked = run("abcdef", 0.0, 5.0, &[1.0, 1.0, 1.8, 1.0, 1.0], 100.0, 10.0);
    assert_eq!(texts(&words(&tracked)), ["abcdef"]);
}

#[test]
fn spaces_come_from_geometry_not_from_the_text_stream() {
    // Un espacio del flujo sin hueco real no separa…
    let mut gs = run("ab", 0.0, 5.0, &[0.5], 100.0, 10.0);
    gs.insert(1, glyph(' ', 5.0, 0.5, 100.0, 10.0));
    assert_eq!(texts(&words(&gs)), ["ab"]);

    // …y un hueco real sin espacio en el flujo sí separa, aunque el flujo venga desordenado.
    let mut gs = run("decontraseñas", 0.0, 5.0, &[0.0, 3.0], 100.0, 10.0);
    gs.reverse();
    assert_eq!(texts(&words(&gs)), ["de", "contraseñas"]);
}

#[test]
fn italic_overhang_over_a_real_space_still_splits_words() {
    // Tesis, pág. idx 46: «Not feeling» en Times cursiva a 11 pt. La caja de la «f» cursiva
    // sobresale a la izquierda hasta tapar casi todo el espacio (0,07 em de hueco entre cajas),
    // pero el flujo trae un espacio de 0,25 em entre ambos glifos: es un espacio real.
    let size = 11.0;
    let mut gs = run("Not", 0.0, 5.0, &[0.0, 0.0], 100.0, size);
    gs.push(glyph(' ', 15.0, 2.76, 100.0, size));
    gs.extend(run("feeling", 15.8, 5.0, &[0.0; 6], 100.0, size));
    assert_eq!(texts(&words(&gs)), ["Not", "feeling"]);
    // «of mispricing»: la caja de la «f» sobresale a la derecha sobre el espacio (0,06 em de
    // hueco entre cajas).
    let mut gs = run("of", 0.0, 5.0, &[-2.0], 100.0, size);
    gs.push(glyph(' ', 5.0, 2.76, 100.0, size));
    gs.extend(run("mis", 8.65, 5.0, &[0.0, 0.0], 100.0, size));
    assert_eq!(texts(&words(&gs)), ["of", "mis"]);
}

#[test]
fn style_changes_inside_a_word_make_separate_spans() {
    let mut gs = run("abc", 0.0, 5.0, &[0.0, 0.0], 100.0, 10.0);
    gs[2].bold = true;
    gs[2].font = "Carlito-Bold".into();
    let ws = words(&gs);
    assert_eq!(ws.len(), 1);
    let spans: Vec<(&str, bool)> = ws[0]
        .spans
        .iter()
        .map(|s| (s.text.as_str(), s.bold))
        .collect();
    assert_eq!(spans, [("ab", false), ("c", true)]);
    assert_eq!(ws[0].bbox.x0, 0.0);
    assert_eq!(ws[0].bbox.x1, 15.0);
}

#[test]
fn every_visible_glyph_ends_up_in_exactly_one_word() {
    let gs = run("hola mundo", 0.0, 5.0, &[0.0; 9], 100.0, 10.0);
    let total: usize = words(&gs).iter().map(|w| w.text.chars().count()).sum();
    assert_eq!(total, 9); // el espacio del flujo no cuenta
}

// ---------- líneas ----------

#[test]
fn baselines_within_three_tenths_of_size_share_a_line() {
    let mut gs = run("ab", 0.0, 5.0, &[], 100.0, 10.0);
    gs.extend(run("cd", 20.0, 5.0, &[0.0], 102.5, 10.0)); // +0,25 × size
    let ls = lines(words(&gs));
    assert_eq!(ls.len(), 1);
    assert_eq!(ls[0].text(), "ab cd");

    let mut gs = run("ab", 0.0, 5.0, &[0.0], 100.0, 10.0);
    gs.extend(run("cd", 20.0, 5.0, &[0.0], 104.0, 10.0)); // +0,40 × size
    let ls = lines(words(&gs));
    assert_eq!(ls.iter().map(Line::text).collect::<Vec<_>>(), ["ab", "cd"]);
}

#[test]
fn superscript_stays_in_the_line_as_its_own_span() {
    // «x²»: el 2 a 0,6 × size y elevado 0,35 × size, pegado a la x.
    let mut gs = vec![glyph('x', 0.0, 5.0, 100.0, 10.0)];
    gs.push(glyph('2', 5.2, 3.0, 96.5, 6.0));
    gs.extend(run("mas", 20.0, 5.0, &[0.0, 0.0], 100.0, 10.0));
    let ls = lines(words(&gs));
    assert_eq!(ls.len(), 1);
    assert_eq!(ls[0].baseline, 100.0);
    assert_eq!(ls[0].text(), "x2 mas");
    let sup = &ls[0].words[0];
    assert_eq!(sup.spans.len(), 2);
    assert_eq!(sup.spans[1].text, "2");
    assert_eq!(sup.spans[1].size, 6.0);
}

#[test]
fn detached_superscript_word_also_stays_in_the_line() {
    // Llamada de nota separada por un hueco: palabra propia, pero en la misma línea.
    let mut gs = run("texto", 0.0, 5.0, &[0.0; 4], 100.0, 10.0);
    gs.push(glyph('1', 28.0, 3.0, 96.0, 6.0));
    let ls = lines(words(&gs));
    assert_eq!(ls.len(), 1);
    assert_eq!(ls[0].text(), "texto 1");
}

#[test]
fn lines_come_top_to_bottom_and_words_left_to_right() {
    let mut gs = run("dos", 0.0, 5.0, &[0.0, 0.0], 120.0, 10.0);
    gs.extend(run("b", 30.0, 5.0, &[], 100.0, 10.0));
    gs.extend(run("a", 0.0, 5.0, &[], 100.0, 10.0));
    let ls = lines(words(&gs));
    assert_eq!(
        ls.iter().map(Line::text).collect::<Vec<_>>(),
        ["a b", "dos"]
    );
}

// ---------- bloques ----------

fn para(rows: &[(&str, f32, f32, f32)]) -> Vec<Line> {
    // (texto, x0, baseline, size); palabras separadas por espacios en `texto`.
    let mut gs = Vec::new();
    for &(text, x0, baseline, size) in rows {
        let mut x = x0;
        for word in text.split(' ') {
            let n = word.chars().count();
            gs.extend(run(word, x, 0.5 * size, &vec![0.0; n], baseline, size));
            x += n as f32 * 0.5 * size + 0.3 * size;
        }
    }
    lines(words(&gs))
}

#[test]
fn large_vertical_gap_starts_a_new_block() {
    // size 10: interlineado 12 (hueco 2) → mismo bloque; salto de 25 (hueco 15 > 12) → otro.
    let ls = para(&[
        ("uno", 0.0, 100.0, 10.0),
        ("dos", 0.0, 112.0, 10.0),
        ("tres", 0.0, 137.0, 10.0),
    ]);
    let bs = blocks(ls);
    assert_eq!(bs.len(), 2);
    assert_eq!(block_lines(&bs[0]), ["uno", "dos"]);
    assert_eq!(block_lines(&bs[1]), ["tres"]);
}

#[test]
fn font_size_change_over_fifteen_percent_starts_a_new_block() {
    let ls = para(&[
        ("titulo", 0.0, 100.0, 12.0),
        ("cuerpo", 0.0, 113.0, 10.0), // 10/12 → 16,7 %
        ("sigue", 0.0, 125.0, 11.0),  // 10/11 → 9 %
    ]);
    let bs = blocks(ls);
    assert_eq!(bs.len(), 2);
    assert_eq!(block_lines(&bs[0]), ["titulo"]);
    assert_eq!(block_lines(&bs[1]), ["cuerpo", "sigue"]);
}

#[test]
fn far_apart_columns_on_one_line_become_separate_blocks() {
    let ls = para(&[
        ("etiqueta uno", 0.0, 100.0, 10.0),
        ("1", 300.0, 100.0, 10.0),
        ("etiqueta dos", 0.0, 112.0, 10.0),
        ("22", 295.0, 112.0, 10.0),
    ]);
    assert_eq!(ls.len(), 2);
    let bs = blocks(ls);
    assert_eq!(bs.len(), 2);
    assert_eq!(block_lines(&bs[0]), ["etiqueta uno", "etiqueta dos"]);
    assert_eq!(block_lines(&bs[1]), ["1", "22"]);
}

#[test]
fn alignment_is_detected_from_line_edges() {
    let left = blocks(para(&[
        ("aaaa aaaa", 0.0, 100.0, 10.0),
        ("aa", 0.0, 112.0, 10.0),
    ]));
    assert_eq!(left[0].align, Align::Left);

    let right = blocks(para(&[
        ("aaaa aaaa", 0.0, 100.0, 10.0),
        ("aa", 33.0, 112.0, 10.0),
    ]));
    assert_eq!(right[0].align, Align::Right);

    let center = blocks(para(&[
        ("aaaa aaaa", 0.0, 100.0, 10.0),
        ("aa", 16.5, 112.0, 10.0),
    ]));
    assert_eq!(center[0].align, Align::Center);

    // Justificado: todas las líneas salvo la última llegan al mismo borde derecho.
    let mut gs = Vec::new();
    for (i, gap) in [3.0f32, 5.0, 4.0].iter().enumerate() {
        let b = 100.0 + 12.0 * i as f32;
        let w2 = 90.0 - 40.0 - gap; // primera palabra 40 pt; la segunda acaba en x = 90
        gs.extend(run("aaaaaaaa", 0.0, 5.0, &[0.0; 7], b, 10.0));
        gs.extend(run("bbbb", 40.0 + gap, w2 / 4.0, &[0.0; 3], b, 10.0));
    }
    gs.extend(run("fin", 0.0, 5.0, &[0.0; 2], 136.0, 10.0));
    let just = blocks(lines(words(&gs)));
    assert_eq!(just.len(), 1);
    assert_eq!(just[0].align, Align::Justify);
}

// ---------- corpus ----------

#[test]
fn xls_page1_words_split_where_glyphs_are_far_apart() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let content = page(XLS, 1);
    let ws = words(&content.glyphs);
    let all = texts(&ws);
    for glued in ["decontraseñas", "consideradoroto", "manager(Vault"] {
        assert!(
            !all.iter().any(|w| w.contains(glued)),
            "palabra pegada «{glued}»"
        );
    }
    for part in [
        "de",
        "contraseñas.",
        "considerado",
        "roto.",
        "manager",
        "(Vault,",
    ] {
        assert!(all.iter().any(|w| w == part), "falta la palabra «{part}»");
    }
    // Dentro de su línea, «hashing» y «de» van seguidas y separadas.
    let ls = lines(ws);
    assert!(
        ls.iter().any(|l| l.text().contains("para hashing de")),
        "no aparece «para hashing de»"
    );
    // No se pierde ni se duplica ningún glifo visible.
    let visible = content
        .glyphs
        .iter()
        .filter(|g| !g.ch.is_whitespace())
        .count();
    let in_lines: usize = ls
        .iter()
        .flat_map(|l| &l.words)
        .map(|w| w.text.chars().count())
        .sum();
    assert_eq!(in_lines, visible);
}

#[test]
fn xls_page0_metric_label_and_value_share_a_line_far_apart() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let content = page(XLS, 0);
    let ls = lines(words(&content.glyphs));
    let line = ls
        .iter()
        .find(|l| l.text().starts_with("Hallazgos brutos detectados"))
        .unwrap();
    assert_eq!(line.text(), "Hallazgos brutos detectados 163");
    let n = line.words.len();
    let (label_end, value) = (&line.words[n - 2], &line.words[n - 1]);
    assert_eq!(label_end.text, "detectados");
    assert_eq!(value.text, "163");
    let gap = value.bbox.x0 - label_end.bbox.x1;
    assert!(gap > 5.0 * 11.0, "hueco de {gap} pt");
    assert!((line.baseline - 180.75).abs() < 0.5, "{}", line.baseline);
}

#[test]
fn xls_page0_blocks_detect_right_aligned_number_column() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let content = page(XLS, 0);
    let bs = blocks(lines(words(&content.glyphs)));
    let numbers = bs
        .iter()
        .find(|b| block_lines(b).first().is_some_and(|t| t == "163"))
        .unwrap_or_else(|| {
            panic!(
                "sin bloque de cifras: {:?}",
                bs.iter().map(block_lines).collect::<Vec<_>>()
            )
        });
    assert_eq!(
        block_lines(numbers),
        ["163", "127", "36", "1247", "4.2", "18"]
    );
    assert_eq!(numbers.align, Align::Right);

    let labels = bs
        .iter()
        .find(|b| {
            block_lines(b)
                .first()
                .is_some_and(|t| t == "Hallazgos brutos detectados")
        })
        .unwrap();
    assert_eq!(labels.lines.len(), 6);
    assert_eq!(labels.align, Align::Left);

    // El título (18 pt) no se mezcla con el cuerpo (11 pt).
    let title = bs
        .iter()
        .find(|b| {
            block_lines(b)
                .first()
                .is_some_and(|t| t.starts_with("Anexo"))
        })
        .unwrap();
    assert_eq!(title.lines.len(), 1);
}

// ---------- ronda de correcciones 1 ----------

const TESIS: Role = Role::Thesis;

#[test]
fn single_letter_words_stay_split() {
    // «a y o»: solo huecos de espacio (0,21 × size), ninguno dentro de palabra.
    let gs = run("ayo", 0.0, 5.0, &[2.1, 2.1], 100.0, 10.0);
    assert_eq!(texts(&words(&gs)), ["a", "y", "o"]);
}

#[test]
fn script_sized_glyph_overlapping_the_host_is_its_own_line() {
    // Letra pequeña elevada 0,5 × size pero encima de un glifo de la fila: no es superíndice.
    let mut gs = run("abc", 0.0, 5.0, &[0.0, 0.0], 100.0, 10.0);
    gs.push(glyph('n', 5.0, 3.0, 95.0, 6.0));
    let ls = lines(words(&gs));
    assert_eq!(ls.iter().map(Line::text).collect::<Vec<_>>(), ["n", "abc"]);
}

#[test]
fn raised_glyph_of_almost_full_size_is_its_own_line() {
    // 0,8 × size (≥ 0,75) elevado 0,5 × size: otra línea, aunque esté pegado.
    let mut gs = run("abc", 0.0, 5.0, &[0.0, 0.0], 100.0, 10.0);
    gs.push(glyph('z', 15.2, 4.0, 95.0, 8.0));
    let ls = lines(words(&gs));
    assert_eq!(ls.iter().map(Line::text).collect::<Vec<_>>(), ["z", "abc"]);
}

#[test]
fn double_spaced_paragraph_is_one_block_but_a_double_gap_splits() {
    // size 10, paso 23 pt (2,3 em) en 5 líneas, y luego un salto de 2 × el paso.
    let ls = para(&[
        ("uno uno", 0.0, 100.0, 10.0),
        ("dos dos", 0.0, 123.0, 10.0),
        ("tres tres", 0.0, 146.0, 10.0),
        ("cuatro cuatro", 0.0, 169.0, 10.0),
        ("cinco", 0.0, 192.0, 10.0),
        ("otro", 0.0, 238.0, 10.0),
    ]);
    let bs = blocks(ls);
    assert_eq!(
        bs.len(),
        2,
        "{:?}",
        bs.iter().map(block_lines).collect::<Vec<_>>()
    );
    assert_eq!(bs[0].lines.len(), 5);
    assert_eq!(block_lines(&bs[1]), ["otro"]);
}

#[test]
fn wide_justified_spaces_do_not_fragment_a_line() {
    // Espacios de 1,2 em en una línea justificada de espacios anchos: no es una columna.
    let mut gs = Vec::new();
    let mut x = 0.0;
    // Cinco palabras (4 huecos): una línea de prosa.
    for _ in 0..5 {
        gs.extend(run("aaaa", x, 5.0, &[0.0; 3], 100.0, 10.0));
        x += 20.0 + 12.0;
    }
    gs.extend(run("bbbb", 0.0, 5.0, &[0.0; 3], 112.0, 10.0));
    let bs = blocks(lines(words(&gs)));
    assert_eq!(
        bs.len(),
        1,
        "{:?}",
        bs.iter().map(block_lines).collect::<Vec<_>>()
    );
    assert_eq!(block_lines(&bs[0])[0], "aaaa aaaa aaaa aaaa aaaa");
}

#[test]
fn equal_width_column_ties_to_left() {
    // Mismo ancho en todas las líneas: izquierda y derecha coinciden; se desempata a Left.
    let bs = blocks(para(&[
        ("123", 300.0, 100.0, 10.0),
        ("456", 300.0, 112.0, 10.0),
        ("789", 300.0, 124.0, 10.0),
    ]));
    assert_eq!(bs.len(), 1);
    assert_eq!(bs[0].align, Align::Left);
}

#[test]
fn xls_page0_line_boxes_do_not_overlap_vertically() {
    sp_examples::skip_unless!(Role::Spreadsheet);
    let content = page(XLS, 0);
    let ls = lines(words(&content.glyphs));
    for pair in ls.windows(2) {
        assert!(
            pair[0].bbox.y1 <= pair[1].bbox.y0 + 0.01,
            "«{}» {:?} solapa con «{}» {:?}",
            pair[0].text(),
            pair[0].bbox,
            pair[1].text(),
            pair[1].bbox
        );
    }
}

#[test]
fn thesis_double_spaced_body_forms_few_blocks() {
    sp_examples::skip_unless!(Role::Thesis);
    for idx in [20, 30] {
        let content = page(TESIS, idx);
        let ls = lines(words(&content.glyphs));
        let n_lines = ls.len();
        let bs = blocks(ls);
        assert!(
            bs.len() * 3 <= n_lines,
            "idx {idx}: {} bloques para {n_lines} líneas",
            bs.len()
        );
    }
    let content = page(TESIS, 20);
    let bs = blocks(lines(words(&content.glyphs)));
    let first = bs
        .iter()
        .find(|b| block_lines(b)[0].starts_with("El presente capítulo"))
        .unwrap();
    assert_eq!(first.lines.len(), 14);
    assert!(
        block_lines(first)
            .last()
            .is_some_and(|t| t.ends_with("objetivos del proyecto."))
    );
}

// ---------- ronda de correcciones 2 ----------

#[test]
fn two_word_line_with_a_two_em_gap_is_two_fragments() {
    let ls = para(&[
        ("izquierda", 0.0, 100.0, 10.0),
        ("derecha", 65.0, 100.0, 10.0),
    ]);
    // «izquierda» acaba en 45: hueco de 20 pt = 2 em.
    assert_eq!(ls.len(), 1);
    let bs = blocks(ls);
    assert_eq!(
        bs.iter().map(block_lines).collect::<Vec<_>>(),
        [["izquierda"], ["derecha"]]
    );
}

#[test]
fn three_cell_row_with_moderate_gaps_is_three_fragments() {
    // Celdas de 10 pt de ancho con huecos de 15 y 25 pt (1,5 y 2,5 em).
    let ls = para(&[
        ("aa", 0.0, 100.0, 10.0),
        ("bb", 25.0, 100.0, 10.0),
        ("cc", 60.0, 100.0, 10.0),
    ]);
    assert_eq!(ls.len(), 1);
    let bs = blocks(ls);
    assert_eq!(
        bs.iter().map(block_lines).collect::<Vec<_>>(),
        [["aa"], ["bb"], ["cc"]]
    );
}

#[test]
fn cover_like_lines_at_a_five_em_step_stay_separate() {
    // Portada: líneas del mismo tamaño muy espaciadas (paso 50 pt = 5 em): no es interlineado.
    let ls = para(&[
        ("universidad", 0.0, 100.0, 10.0),
        ("facultad", 0.0, 150.0, 10.0),
        ("programa", 0.0, 200.0, 10.0),
        ("autor", 0.0, 250.0, 10.0),
    ]);
    assert_eq!(blocks(ls).len(), 4);
}

// ---------- texto con espaciado entre letras (tracking) ----------

#[test]
fn tracked_letters_join_but_word_gaps_still_split() {
    // size 20: letras a 0,20 em (4 pt) y palabras a 0,68 em (13,6 pt), sin espacios en el flujo.
    let gs = run(
        "TABLADE",
        0.0,
        12.0,
        &[4.0, 4.0, 4.0, 4.0, 13.6, 4.0],
        100.0,
        20.0,
    );
    assert_eq!(texts(&words(&gs)), ["TABLA", "DE"]);
}

#[test]
fn widely_tracked_label_joins() {
    // «01» a 8 pt con 0,56 em entre letras (rótulo de diapositiva).
    let gs = run("01", 0.0, 4.4, &[4.5], 100.0, 8.0);
    assert_eq!(texts(&words(&gs)), ["01"]);
}

#[test]
fn a_real_space_in_the_stream_keeps_tracked_letters_apart() {
    let mut gs = run("ab", 0.0, 4.4, &[4.5], 100.0, 8.0);
    gs.insert(1, glyph(' ', 4.4, 0.5, 100.0, 8.0));
    assert_eq!(texts(&words(&gs)), ["a", "b"]);
}

const PPT: Role = Role::Presentation;

#[test]
fn ppt_tracked_titles_and_labels_are_whole_words() {
    sp_examples::skip_unless!(Role::Presentation);
    let t2 = texts(&words(&page(PPT, 2).glyphs));
    assert!(t2.contains(&"01".to_string()), "{t2:?}");
    assert!(!t2.contains(&"0".to_string()), "{t2:?}");
    let t1 = texts(&words(&page(PPT, 1).glyphs));
    for w in ["TABLA", "DE", "CONTENIDO", "TÍTULO"] {
        assert!(t1.contains(&w.to_string()), "falta {w}: {t1:?}");
    }
    // El texto normal de la misma diapositiva no cambia.
    for w in ["PROBLEMA", "OBJETIVO"] {
        assert!(t1.contains(&w.to_string()), "falta {w}: {t1:?}");
    }
}

// ---------- tracking de línea ----------

#[test]
fn line_tracking_is_the_median_gap_inside_words() {
    // size 10: 1 pt (0,10 em) entre letras y 6 pt entre palabras.
    let gs = run("abcdef", 0.0, 5.0, &[1.0, 1.0, 6.0, 1.0, 1.0], 100.0, 10.0);
    let ls = lines(words(&gs));
    assert_eq!(texts(&ls[0].words), ["abc", "def"]);
    assert!(
        (ls[0].tracking() - 1.0).abs() < 1e-3,
        "{}",
        ls[0].tracking()
    );
}

#[test]
fn line_tracking_is_zero_without_extra_gaps_or_pairs() {
    let tight = run("abcd", 0.0, 5.0, &[0.0, 0.0, 0.0], 100.0, 10.0);
    assert_eq!(lines(words(&tight))[0].tracking(), 0.0);
    // Una sola letra por palabra: no hay pares dentro de palabra.
    let lone = run("ab", 0.0, 5.0, &[8.0], 100.0, 10.0);
    assert_eq!(lines(words(&lone))[0].tracking(), 0.0);
    // Glifos con la misma caja (ligaduras, texto vertical) no cuentan.
    let mut stacked = run("ab", 0.0, 5.0, &[0.0], 100.0, 10.0);
    stacked[1].bbox = stacked[0].bbox;
    assert_eq!(lines(words(&stacked))[0].tracking(), 0.0);
}

#[test]
fn rotated_text_has_no_tracking() {
    // Girado 45°: las cajas avanzan en x con hueco, pero no es espaciado de letra.
    let mut gs = run("abc", 0.0, 5.0, &[1.0, 1.0], 100.0, 10.0);
    for g in &mut gs {
        g.rotation_deg = 45.0;
    }
    let ls = lines(words(&gs));
    assert_eq!(ls[0].text(), "abc");
    assert_eq!(ls[0].tracking(), 0.0);
}

#[test]
fn absurd_font_sizes_never_panic_the_fragment_limit() {
    // Una línea de prosa (≥ 4 huecos) con tamaño negativo o NaN: `f32::clamp` entraría en pánico
    // con `min > max` o con un límite NaN.
    for size in [-12.0, f32::NAN, f32::INFINITY] {
        let mut gs = run("abcde", 0.0, 5.0, &[3.0, 3.0, 3.0, 3.0], 100.0, 10.0);
        for g in &mut gs {
            g.size = size;
        }
        let ws: Vec<Word> = gs
            .iter()
            .flat_map(|g| words(std::slice::from_ref(g)))
            .collect();
        assert_eq!(ws.len(), 5);
        let line = Line {
            bbox: Rect {
                x0: 0.0,
                y0: 92.0,
                x1: 37.0,
                y1: 102.0,
            },
            baseline: 100.0,
            words: ws,
        };
        assert!(!blocks(vec![line]).is_empty(), "{size}");
    }
}
