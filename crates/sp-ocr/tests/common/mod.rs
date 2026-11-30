// Cada archivo de pruebas usa solo una parte de las ayudas.
#![allow(dead_code)]

use std::path::PathBuf;

use sp_ocr::Tesseract;

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// PDF de ejemplo local de `role` (tras `sp_examples::skip_unless!`).
pub fn example(role: sp_examples::Role) -> PathBuf {
    sp_examples::get(role)
}

/// Primera palabra (de 4 letras o más) del texto digital de la página 0 de `role`, en
/// minúsculas: en un CV, el nombre de la persona. Así las pruebas no escriben datos de los
/// ejemplos en el código.
pub fn first_word(role: sp_examples::Role) -> String {
    let text = sp_pdf::test_service()
        .open(&example(role), None)
        .unwrap()
        .page_text(0)
        .unwrap();
    text.split(|c: char| !c.is_alphabetic())
        .find(|w| w.chars().count() >= 4)
        .unwrap()
        .to_lowercase()
}

/// Tesseract de `vendor/tesseract`. Si falta, imprime `SKIP` y devuelve `None`; con
/// `SP_REQUIRE_TESSERACT` definida, la ausencia hace fallar la prueba.
pub fn tesseract() -> Option<Tesseract> {
    let dir = repo_root().join("vendor/tesseract");
    let tess = Tesseract::new(&dir, std::env::temp_dir().join("sp-ocr-sin-modelos"));
    match tess.probe() {
        Ok(()) => Some(tess),
        Err(why) => {
            assert!(
                std::env::var_os("SP_REQUIRE_TESSERACT").is_none(),
                "SP_REQUIRE_TESSERACT=1 pero Tesseract no está listo: {why}"
            );
            eprintln!("SKIP falta vendor/tesseract: {why}");
            None
        }
    }
}
