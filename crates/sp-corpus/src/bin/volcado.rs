//! `cargo run -p sp-corpus --bin volcado -- <pdf> [--trazos] [--fuentes] [--lineas]`
//!
//! Herramienta local de diagnóstico de PDF → Word: imprime en stderr el análisis de documento de
//! `sp-reflow` (página, tipo, caja y texto de cada elemento) y, con `--trazos`, los caminos de
//! cada página. Muestra contenido del documento: solo para los PDF de prueba, nunca en la app.

use sp_pdf::PdfService;
use sp_reflow::{DocItem, DocumentAnalyzer};
use std::path::PathBuf;
use std::process::ExitCode;

fn short(s: &str) -> String {
    let one: String = s.replace('\n', " ⏎ ");
    if one.chars().count() > 90 {
        format!("{}…", one.chars().take(90).collect::<String>())
    } else {
        one
    }
}

fn describe(it: &DocItem, depth: usize, page: usize) {
    let pad = "  ".repeat(depth);
    let (kind, bbox) = match it {
        DocItem::Heading { level, block } => (format!("Título{level}"), Some(block.bbox)),
        DocItem::Paragraph(b) => (format!("Párrafo/{:?}", b.align), Some(b.bbox)),
        DocItem::ListItem {
            ordered,
            level,
            block,
            ..
        } => (
            format!("Lista(ord={ordered},niv={level})"),
            Some(block.bbox),
        ),
        DocItem::Code(b) => ("Código".into(), Some(b.bbox)),
        DocItem::Table(t) => (
            format!("Tabla {}×{} {:?}", t.rows(), t.cols(), t.kind),
            Some(t.bbox),
        ),
        DocItem::Image(im) => ("Imagen".into(), Some(im.bbox)),
        DocItem::Rule {
            x0, x1, y, width, ..
        } => (
            format!("Filete {x0:.0}–{x1:.0} y={y:.1} grosor={width:.2}"),
            None,
        ),
        DocItem::Shape(s) => (
            format!(
                "Forma {:?} relleno={:?} trazo={:?}",
                s.kind, s.fill, s.stroke
            ),
            Some(s.bbox),
        ),
        DocItem::Tabbed { rows, right_edge } => (
            format!("Tabulada({} filas, tab {right_edge:.0})", rows.len()),
            rows.first().map(|(l, _)| l.bbox),
        ),
        DocItem::PageBreak => ("SaltoPágina".into(), None),
        DocItem::Columns { cols, .. } => {
            eprintln!("{pad}[p{page}] Columnas ({})", cols.len());
            for (i, c) in cols.iter().enumerate() {
                eprintln!("{pad}  columna {i}:");
                for n in c {
                    describe(n, depth + 2, page);
                }
            }
            return;
        }
    };
    let b = bbox.map_or(String::new(), |b| {
        format!("({:.0},{:.0})-({:.0},{:.0})", b.x0, b.y0, b.x1, b.y1)
    });
    eprintln!("{pad}[p{page}] {kind} {b} «{}»", short(&it.text()));
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(pdf_path) = args.iter().find(|a| !a.starts_with("--")) else {
        eprintln!("uso: volcado <pdf> [--trazos] [--fuentes] [--lineas]");
        return ExitCode::from(2);
    };
    let paths = args.iter().any(|a| a == "--trazos");
    let fonts = args.iter().any(|a| a == "--fuentes");
    let baselines = args.iter().any(|a| a == "--lineas");
    let cfg = sp_corpus::Config::new(PathBuf::from("."), PathBuf::from("."));
    let run = || -> sp_core::SpResult<()> {
        let svc = PdfService::new(&cfg.pdfium_dir)?;
        let doc = svc.open(std::path::Path::new(pdf_path), None)?;
        let mut an = DocumentAnalyzer::new();
        for i in 0..doc.page_count() {
            let page = doc.extract_page(i)?;
            eprintln!(
                "== página {} ({:.0}×{:.0} pt): {} glifos, {} imágenes, {} caminos",
                i + 1,
                page.width,
                page.height,
                page.glyphs.len(),
                page.images.len(),
                page.paths.len()
            );
            if paths {
                for p in &page.paths {
                    eprintln!(
                        "   camino {:?} ({:.1},{:.1})-({:.1},{:.1}) relleno={:?} trazo={:?} grosor={:.2} z={}",
                        p.kind,
                        p.bbox.x0,
                        p.bbox.y0,
                        p.bbox.x1,
                        p.bbox.y1,
                        p.fill,
                        p.stroke,
                        p.stroke_width,
                        p.z
                    );
                }
            }
            if fonts {
                let mut seen: std::collections::BTreeMap<(String, bool, bool), usize> =
                    std::collections::BTreeMap::new();
                for g in &page.glyphs {
                    *seen.entry((g.font.clone(), g.bold, g.italic)).or_default() += 1;
                }
                for ((f, b, i), n) in seen {
                    eprintln!("   fuente {f} negrita={b} cursiva={i}: {n} glifos");
                }
            }
            if baselines {
                for l in sp_reflow::lines(sp_reflow::words(&page.glyphs)) {
                    let text: String = l.text().chars().take(30).collect();
                    eprintln!(
                        "   línea base={:.1} x0={:.1} «{text}»",
                        l.baseline, l.bbox.x0
                    );
                }
            }
            an.push_page(page);
        }
        let analysis = an.finish()?;
        for (i, m) in analysis.page_modes.iter().enumerate() {
            println!("[p{}] modo {m:?}", i + 1);
        }
        for (it, page) in analysis.items.iter().zip(&analysis.item_pages) {
            describe(it, 0, page + 1);
        }
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e} ({:?})", e.detail);
            ExitCode::from(1)
        }
    }
}
