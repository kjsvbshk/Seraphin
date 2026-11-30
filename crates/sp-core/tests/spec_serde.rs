#![allow(clippy::unwrap_used)]

use serde_json::json;
use sp_core::{JobSpec, OutputTarget};
use std::path::PathBuf;

#[test]
fn job_spec_deserializes_from_frontend_json() {
    let spec: JobSpec = serde_json::from_value(json!({
        "tool": "convert",
        "inputs": ["C:/a/b.pdf"],
        "options": { "to": "png" },
        "output": { "folder": "C:/salida" }
    }))
    .unwrap();
    assert_eq!(spec.tool, "convert");
    assert_eq!(spec.inputs, vec![PathBuf::from("C:/a/b.pdf")]);
    assert_eq!(
        spec.output,
        OutputTarget::Folder(PathBuf::from("C:/salida"))
    );
}

#[test]
fn output_target_next_to_input_and_default_options() {
    let spec: JobSpec = serde_json::from_value(json!({
        "tool": "convert", "inputs": [], "output": "next_to_input"
    }))
    .unwrap();
    assert_eq!(spec.output, OutputTarget::NextToInput);
    assert!(spec.options.is_null());
}

#[test]
fn unknown_output_target_is_rejected() {
    let r: Result<OutputTarget, _> = serde_json::from_value(json!("everywhere"));
    assert!(r.is_err());
}
