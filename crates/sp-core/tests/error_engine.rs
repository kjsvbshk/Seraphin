#![allow(clippy::unwrap_used)]

use sp_core::{ErrorCode, SpError};

#[test]
fn engine_is_omitted_when_none_and_serialized_when_set() {
    let plain = serde_json::to_value(SpError::new(ErrorCode::EngineFailed)).unwrap();
    assert!(plain.get("engine").is_none());
    let tagged =
        serde_json::to_value(SpError::new(ErrorCode::EngineFailed).with_engine("ms_office"))
            .unwrap();
    assert_eq!(tagged["engine"], "ms_office");
    assert_eq!(tagged["code"], "engine_failed");
}

#[test]
fn user_detail_is_flagged_only_when_marked() {
    let technical =
        serde_json::to_value(SpError::with_detail(ErrorCode::EngineFailed, "soffice: 1")).unwrap();
    assert_eq!(technical["user_detail"], false);
    let user = serde_json::to_value(SpError::with_user_detail(
        ErrorCode::Unsupported,
        "El ZIP no contiene archivos compatibles",
    ))
    .unwrap();
    assert_eq!(user["user_detail"], true);
    assert_eq!(user["detail"], "El ZIP no contiene archivos compatibles");
    // Ida y vuelta (el frontend no lo reenvía, pero la forma es estable).
    let back: SpError = serde_json::from_value(user).unwrap();
    assert!(back.user_detail);
    // Añadir el motor no pierde la marca.
    let tagged = SpError::with_user_detail(ErrorCode::Unsupported, "x").with_engine("image");
    assert!(tagged.user_detail);
}

#[test]
fn messages_are_generic_about_the_file_kind() {
    assert_eq!(
        SpError::new(ErrorCode::Password).message_es(),
        "El archivo está protegido con contraseña."
    );
    assert_eq!(
        SpError::new(ErrorCode::CorruptPdf).message_es(),
        "El archivo está dañado o no es válido."
    );
}

#[test]
fn no_text_found_has_its_own_code_and_message() {
    let e = serde_json::to_value(SpError::new(ErrorCode::NoTextFound)).unwrap();
    assert_eq!(e["code"], "no_text_found");
    assert_eq!(
        e["message"],
        "El OCR no encontró texto legible en el documento."
    );
}
