//! El corpus de ejemplos locales (`sp_examples`: `docs/examples/` o `SP_EXAMPLES_DIR`, con su
//! manifiesto) cumple los umbrales de la spec §2.1 (lento: convierte los seis PDF y, si hay
//! LibreOffice, hace las idas y vueltas). Sin los ejemplos, la prueba se salta con aviso
//! (`SP_REQUIRE_EXAMPLES=1` la hace fallar). Sin LibreOffice, los umbrales de ida y vuelta se
//! saltan con un mensaje visible; con `SP_REQUIRE_LIBREOFFICE=1`, su ausencia hace fallar.
//!
//! Es lento (~2 min en debug con LibreOffice): va marcado `#[ignore]` y se ejecuta aparte con
//! `cargo test -p sp-corpus -- --ignored`.
#![allow(clippy::unwrap_used)]

use sp_examples::Role;
use std::path::Path;

#[test]
#[ignore = "lento: convierte el corpus completo; cargo test -p sp-corpus -- --ignored"]
fn corpus_meets_the_spec_thresholds() {
    sp_examples::skip_unless!(
        Role::Spreadsheet,
        Role::Presentation,
        Role::Thesis,
        Role::Manual,
        Role::Cv1,
        Role::Cv2,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Salidas bajo target/, nunca junto a los ejemplos.
    let cfg = sp_corpus::Config::new(sp_examples::dir(), root.join("target/corpus-test"));
    if cfg.soffice.is_none() {
        eprintln!(
            "AVISO: LibreOffice no encontrado: se saltan los umbrales de ida y vuelta \
             (diferencia visual de la presentación, páginas de Word, palabras tras xlsx → PDF)."
        );
    }
    let report = sp_corpus::run(&cfg).unwrap();
    let md = sp_corpus::to_markdown(&report);
    eprintln!("{md}");
    assert_eq!(
        report.files.len(),
        Role::ALL.len(),
        "el corpus tiene seis PDF"
    );
    assert!(report.passed(), "umbrales de §2.1 sin cumplir:\n{md}");
}
