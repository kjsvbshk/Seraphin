//! La página en blanco que se intercala al organizar: un PDF propio de una sola página.

use std::fs::File;
use std::io::Write;
use std::path::Path;

use lopdf::{Document, Object, dictionary};
use sp_core::SpResult;

/// Crea en `path` (que no debe existir) un PDF de una página en blanco de `width` x `height`
/// puntos.
pub(crate) fn write_blank(path: &Path, width: f32, height: f32) -> SpResult<()> {
    let mut doc = Document::with_version("1.5");
    let tree = doc.new_object_id();
    let page = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => tree,
        "MediaBox" => vec![0.into(), 0.into(), Object::Real(width), Object::Real(height)],
        "Resources" => dictionary! {},
    });
    doc.objects.insert(
        tree,
        dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into(),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", catalog);

    let mut file = File::create_new(path)?;
    doc.save_to(&mut file)?;
    file.flush()?;
    Ok(())
}
