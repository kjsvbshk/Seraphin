//! `cargo run -p sp-corpus -- docs/examples target/corpus`
//!
//! Escribe `<salida>/informe.md` y las conversiones en `<salida>/office` y
//! `<salida>/ida-vuelta`. Código de salida: 0 si se cumplen todos los umbrales evaluados de la
//! spec §2.1 (sin LibreOffice, los de ida y vuelta se saltan con aviso y no cuentan, salvo con
//! `SP_REQUIRE_LIBREOFFICE=1`); 1 si falla alguno; 2 si el arnés no pudo ejecutarse.
//! `SP_CORPUS_VERBOSE=1` lista en stderr las palabras que faltan (nunca van al informe).

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(examples), Some(out)) = (args.next(), args.next()) else {
        eprintln!("uso: corpus <carpeta de PDFs> <carpeta de salida>");
        return ExitCode::from(2);
    };
    let cfg = sp_corpus::Config::new(PathBuf::from(examples), PathBuf::from(out));
    let report = match sp_corpus::run(&cfg) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("el arnés no pudo ejecutarse: {e} ({:?})", e.detail);
            return ExitCode::from(2);
        }
    };
    let md = sp_corpus::to_markdown(&report);
    let path = cfg.out.join("informe.md");
    if let Err(e) = std::fs::write(&path, &md) {
        eprintln!("no se pudo escribir {}: {e}", path.display());
        return ExitCode::from(2);
    }
    println!("{md}");
    eprintln!("informe: {}", path.display());
    if report.skipped() > 0 {
        eprintln!(
            "AVISO: {} umbrales saltados por falta de LibreOffice.",
            report.skipped()
        );
    }
    if report.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
