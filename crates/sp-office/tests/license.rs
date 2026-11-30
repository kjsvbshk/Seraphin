// Microsoft Office (COM, OSPP) solo existe en Windows.
#![cfg(windows)]
#![allow(clippy::unwrap_used)]

//! Interpretación de `OSPP.VBS /dstatus` con salidas reales y derivadas (ver
//! `tests/fixtures/README.md`).

use sp_office::{OfficeLicense, parse_ospp};
use std::path::Path;

fn ospp(name: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ospp")
            .join(name),
    )
    .unwrap()
}

#[test]
fn grace_expired_is_inactive() {
    // Salida real de este equipo: dos productos en «notificaciones» y OneNote gratuito.
    assert_eq!(
        parse_ospp(&ospp("grace-expired.txt")),
        OfficeLicense::Inactive
    );
}

#[test]
fn a_licensed_non_onenote_product_is_active() {
    assert_eq!(parse_ospp(&ospp("licensed.txt")), OfficeLicense::Active);
}

#[test]
fn onenote_free_alone_is_inactive() {
    assert_eq!(
        parse_ospp(&ospp("onenote-only.txt")),
        OfficeLicense::Inactive
    );
}

#[test]
fn empty_or_blockless_output_is_unknown() {
    assert_eq!(parse_ospp(""), OfficeLicense::Unknown);
    assert_eq!(
        parse_ospp("---Processing---\n---Exiting---\n"),
        OfficeLicense::Unknown
    );
}

#[test]
fn onenote_name_does_not_leak_into_the_next_block() {
    // El bloque de OneNote licenciado va primero; el siguiente, no licenciado, no cambia nada.
    let text = "SKU ID: a\nLICENSE NAME: Office 16, Office16OneNoteFreeR_Bypass edition\nLICENSE STATUS:  ---LICENSED---\n\
                SKU ID: b\nLICENSE NAME: Office 16, Office16O365ProPlusR_Grace edition\nLICENSE STATUS:  ---NOTIFICATIONS---\n";
    assert_eq!(parse_ospp(text), OfficeLicense::Inactive);
    let text = text.replace("---NOTIFICATIONS---", "---LICENSED---");
    assert_eq!(parse_ospp(&text), OfficeLicense::Active);
}
