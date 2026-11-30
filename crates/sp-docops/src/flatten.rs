//! Aplanar: las anotaciones y los campos que se ven pasan a ser parte de la página. La copia enseña
//! lo que enseñaba la pantalla y no pierde nada de lo que no se puede dibujar.
//!
//! Comprobado con qpdf 12.4.2 y la PDFium incluida:
//! - `--generate-appearances` solo sabe escribir lo que está en la codificación de la fuente del
//!   campo: con una sin `/Encoding` los acentos salen como «?», y lo mismo otros alfabetos; además
//!   no hace líneas múltiples. No se usa: las apariencias las dibuja PDFium
//!   ([`PdfService::redraw_form_fields`]), como las enseña un visor;
//! - el aplanado de PDFium borra los enlaces, así que aplana qpdf;
//! - qpdf no aplana los campos mientras siga `/NeedAppearances`, y quita el formulario (con su
//!   XFA) aunque queden campos sin dibujar;
//! - al aplanar, qpdf pinta y **quita** toda anotación con apariencia (enlaces, adjuntos,
//!   multimedia…); las ocultas las tira (`all` pinta además las `NoView`; `screen` las tira), y
//!   no mira `/OC`. Una anotación **sin** `/AP` la deja como está, sea cual sea. Por eso las que
//!   hay que conservar pasan por qpdf con la apariencia guardada en otra clave y la recuperan en
//!   una segunda pasada;
//! - qpdf quita la anotación de la página, pero el objeto sigue vivo si algo lo señala (su nota
//!   emergente, una respuesta, la estructura de accesibilidad): a lo que se va a aplanar, y a su
//!   hilo, se le quitan antes el texto y el autor;
//! - con el original como documento principal qpdf conserva su cifrado; `--copy-encryption` se lo
//!   pone igual (contraseñas y permisos) a una copia.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Map, Value, json};
use sp_core::{ErrorCode, SpError, SpResult};
use sp_organize::path_text;
use sp_pdf::PdfService;

use crate::deliver::Expected;
use crate::inspect::Facts;
use crate::job::{Job, password_arg};
use crate::objects::{Objects, rewrite, unreviewable};

const HYBRID_XFA: &str = "El formulario tenía una parte XFA que no se conserva en la copia.";
const HIDDEN: &str = "Lo que estaba oculto sigue oculto en la copia: no se aplanó ni se borró.";
const COMMENTS: &str =
    "Los comentarios aplanados quedan solo como dibujo: el texto escrito en ellos no se conserva.";
const UNFLATTENED: &str = "Algunas notas o resaltados no tenían apariencia que fundir: siguen como \
                           anotaciones que se pueden cambiar, con su texto.";

/// Donde se guarda la apariencia de lo que no se debe aplanar mientras pasa por qpdf.
const SHELF: &str = "/SeraphinAP";
/// No son dibujo: llevan un archivo, multimedia o un destino.
const NEVER_FLATTENED: [&str; 7] = [
    "/Link",
    "/FileAttachment",
    "/Screen",
    "/RichMedia",
    "/3D",
    "/Sound",
    "/Movie",
];
/// Anotaciones cuyo `/Contents` es un texto que escribió alguien.
const MARKUP: [&str; 15] = [
    "/Text",
    "/FreeText",
    "/Line",
    "/Square",
    "/Circle",
    "/Polygon",
    "/PolyLine",
    "/Highlight",
    "/Underline",
    "/Squiggly",
    "/StrikeOut",
    "/Stamp",
    "/Caret",
    "/Ink",
    "/Redact",
];
/// Lo que escribió alguien en un comentario, y quién.
const AUTHORED: [&str; 4] = ["/Contents", "/RC", "/T", "/Subj"];
/// `Invisible`, `Hidden` y `NoView`.
const NOT_ON_SCREEN: i64 = 1 | 2 | 32;

pub(crate) fn flatten(
    job: &mut Job<'_>,
    pdfium: &PdfService,
    input: &str,
    facts: &Facts,
    given: Option<&str>,
    out: &Path,
    notices: &mut Vec<String>,
) -> SpResult<Expected> {
    let password = facts.opening_password(given);
    // De dónde aplana qpdf: del original o de una copia reescrita por PDFium (sin cifrar).
    let mut source = input.to_owned();
    let mut source_password = password;
    let mut rewritten = None;
    let mut objects = Objects::read(job, &source, source_password)?;
    // Antes de reescribir nada.
    let mut hybrid = match &objects {
        Some(objects) => Some(objects.check_xfa()?),
        None => None,
    };
    // Los campos hay que dibujarlos; y si qpdf no sabe contar lo que hay (números mal escritos),
    // la reescritura los deja bien.
    if facts.forms || objects.is_none() {
        let drawn = redraw(job, pdfium, input, facts.encrypted, password)?;
        source = path_text(&drawn)?.to_owned();
        source_password = None;
        rewritten = Some(drawn);
        objects = Objects::read(job, &source, None)?;
    }
    let objects = objects.ok_or_else(unreviewable)?;
    if hybrid.is_none() {
        hybrid = Some(objects.check_xfa()?);
    }
    if facts.forms {
        check_drawn(job, &source, &objects)?;
    }

    let plan = objects.plan();
    // La copia reescrita no lleva el cifrado: se le pone el del original en la última pasada.
    let encryption: Vec<String> = if rewritten.is_some() && facts.encrypted {
        std::iter::once(format!("--copy-encryption={input}"))
            .chain(password.map(|p| format!("--encryption-file-password={p}")))
            .collect()
    } else {
        Vec::new()
    };
    let middle = job.work.path().join("aplanado.pdf");
    let (target, last) = if plan.shelved {
        (middle.as_path(), Vec::new())
    } else {
        (out, encryption.clone())
    };
    let mut options = vec!["--flatten-annotations=screen".to_owned()];
    options.extend(last);
    rewrite(
        job,
        &source,
        source_password,
        objects.update(plan.changes),
        &options,
        target,
    )?;
    if let Some(drawn) = rewritten {
        discard(&drawn);
    }

    if plan.shelved {
        let middle_text = path_text(&middle)?;
        let lost = || {
            SpError::with_detail(
                ErrorCode::InvalidOutput,
                "no se pudieron devolver las apariencias guardadas",
            )
        };
        let objects = Objects::read(job, middle_text, source_password)?.ok_or_else(lost)?;
        let update = objects.update(objects.restored());
        rewrite(job, middle_text, source_password, update, &encryption, out)?;
        discard(&middle);
    }

    for (applies, notice) in [
        (hybrid == Some(true), HYBRID_XFA),
        (plan.hidden, HIDDEN),
        (plan.comments, COMMENTS),
        (plan.unflattened, UNFLATTENED),
    ] {
        if applies {
            notices.push(notice.to_owned());
        }
    }
    Ok(Expected {
        password: password.map(str::to_owned),
        encrypted: facts.encrypted,
        needs_password: !facts.opens_without_password,
        same_as: Some(facts.protection.clone()),
    })
}

/// `true` si es un formulario XFA dinámico (no se puede aplanar).
pub(crate) fn dynamic_xfa(objects: &Objects) -> bool {
    objects.check_xfa().is_err()
}

/// La copia, sin cifrar, con los campos dibujados por PDFium.
fn redraw(
    job: &mut Job<'_>,
    pdfium: &PdfService,
    input: &str,
    encrypted: bool,
    password: Option<&str>,
) -> SpResult<PathBuf> {
    let plain = if encrypted {
        let plain = job.work.path().join("abierto.pdf");
        let mut args: Vec<String> = password_arg(password).into_iter().collect();
        args.extend(["--decrypt", input, path_text(&plain)?].map(str::to_owned));
        job.qpdf(&args)?;
        Some(plain)
    } else {
        None
    };
    let drawn = job.work.path().join("dibujado.pdf");
    let ctx = job.ctx;
    let source = plain.as_deref().unwrap_or(Path::new(input));
    pdfium.redraw_form_fields(source, &drawn, &|| ctx.check())?;
    if let Some(plain) = plain {
        discard(&plain);
    }
    Ok(drawn)
}

/// Borra un temporal en cuanto ya no hace falta (puede llevar el documento sin cifrar). Si no se
/// puede, se va con la carpeta al terminar.
fn discard(path: &Path) {
    let _ = fs::remove_file(path);
}

/// Qué hacer antes de aplanar.
#[derive(Default)]
struct Plan {
    /// Objetos que cambian, como los quiere `--update-from-json`.
    changes: Map<String, Value>,
    /// Hay apariencias guardadas que devolver después.
    shelved: bool,
    /// Algo oculto se queda como anotación.
    hidden: bool,
    /// Se ha quitado el texto de algún comentario aplanado o de su hilo.
    comments: bool,
    /// Algún comentario a la vista no se puede aplanar.
    unflattened: bool,
}

impl Objects {
    /// `true` si es un formulario híbrido (XFA además de campos normales).
    ///
    /// # Errors
    /// `Unsupported` si es dinámico: sus páginas no tienen lo que lleva el formulario.
    fn check_xfa(&self) -> SpResult<bool> {
        let catalog = self.get(&self.trailer, "/Root");
        let form = self.get(catalog, "/AcroForm");
        if form.get("/XFA").is_none() {
            return Ok(false);
        }
        let no_fields = self
            .get(form, "/Fields")
            .as_array()
            .is_none_or(Vec::is_empty);
        if no_fields || self.get(catalog, "/NeedsRendering") == &Value::Bool(true) {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                "Es un formulario XFA dinámico: aplanarlo borraría lo que contiene.",
            ));
        }
        Ok(true)
    }

    /// Quita `/NeedAppearances` (ya está todo dibujado) y guarda la apariencia de lo que no se
    /// debe aplanar.
    fn plan(&self) -> Plan {
        let mut plan = Plan::default();
        let erased = self.erased();
        for (reference, value) in &self.all {
            let Some(value) = value else { continue };
            let mut changed = value.clone();
            let mut differs = self.adjust(&mut changed, &erased, &mut plan);
            // Una nota a la que solo se llega por el `/Popup` de otra no se reconoce sola.
            if erased.contains(reference)
                && let Some(map) = changed.as_object_mut()
                && is_annotation(map)
            {
                differs |= self.erase(map, &mut plan);
            }
            if differs {
                plan.changes
                    .insert(format!("obj:{reference}"), json!({ "value": changed }));
            }
        }
        plan
    }

    /// Los objetos que no pueden conservar texto ni autor: los comentarios que se aplanan, sus
    /// notas emergentes y sus respuestas (y las de estas).
    fn erased(&self) -> BTreeSet<String> {
        let mut erased = BTreeSet::new();
        loop {
            let before = erased.len();
            for (reference, value) in &self.all {
                if let Some(value) = value {
                    self.spread(Some(reference), value, &mut erased);
                }
            }
            if erased.len() == before {
                return erased;
            }
        }
    }

    /// Añade a `erased` lo que toque de `value` (el objeto `reference`, si lo es) y de dentro.
    fn spread(&self, reference: Option<&str>, value: &Value, erased: &mut BTreeSet<String>) {
        match value {
            Value::Object(map) => {
                let listed = reference.is_some_and(|r| erased.contains(r));
                if is_annotation(map)
                    && (listed || self.flattens(map) || self.in_thread(map, erased))
                {
                    erased.extend(reference.map(str::to_owned));
                    let popup = map.get("/Popup").and_then(Value::as_str);
                    erased.extend(popup.map(str::to_owned));
                }
                for inner in map.values() {
                    self.spread(None, inner, erased);
                }
            }
            Value::Array(items) => {
                for inner in items {
                    self.spread(None, inner, erased);
                }
            }
            _ => {}
        }
    }

    /// Un comentario que qpdf va a pintar y quitar de la página.
    fn flattens(&self, map: &Map<String, Value>) -> bool {
        MARKUP.contains(&self.subtype(map)) && !self.is_hidden(map) && self.paints(map)
    }

    /// Una respuesta a algo de `erased`, o su nota emergente.
    fn in_thread(&self, map: &Map<String, Value>, erased: &BTreeSet<String>) -> bool {
        let points = |key: &str| {
            map.get(key)
                .and_then(Value::as_str)
                .is_some_and(|reference| erased.contains(reference))
        };
        // Los campos también tienen `/Parent`: solo cuenta el de las notas emergentes.
        points("/IRT") || (self.subtype(map) == "/Popup" && points("/Parent"))
    }

    fn subtype<'a>(&'a self, map: &'a Map<String, Value>) -> &'a str {
        map.get("/Subtype")
            .and_then(|v| self.resolve(v).as_str())
            .unwrap_or("")
    }

    /// Quita el texto y el autor; `true` si había algo.
    fn erase(&self, map: &mut Map<String, Value>, plan: &mut Plan) -> bool {
        plan.comments |= ["/Contents", "/RC"].iter().any(|&key| {
            map.get(key).is_some_and(|value| {
                // `u:` y el texto, o `b:` y sus bytes; `/RC` puede ser un flujo.
                self.is_stream(value) || self.resolve(value).as_str().is_some_and(|t| t.len() > 2)
            })
        });
        let mut found = false;
        for key in AUTHORED {
            // Hay que quitarlas todas: nada de parar en la primera.
            found |= map.remove(key).is_some();
        }
        found
    }

    /// Repasa `value` y lo que lleve dentro; `true` si cambió algo.
    fn adjust(&self, value: &mut Value, erased: &BTreeSet<String>, plan: &mut Plan) -> bool {
        let mut changed = false;
        match value {
            Value::Object(map) => {
                changed |= map.remove("/NeedAppearances").is_some();
                if is_annotation(map) {
                    changed |= self.annotation(map, erased, plan);
                }
                for inner in map.values_mut() {
                    changed |= self.adjust(inner, erased, plan);
                }
            }
            Value::Array(items) => {
                for inner in items {
                    changed |= self.adjust(inner, erased, plan);
                }
            }
            _ => {}
        }
        changed
    }

    /// Decide sobre una anotación; `true` si la cambia.
    fn annotation(
        &self,
        map: &mut Map<String, Value>,
        erased: &BTreeSet<String>,
        plan: &mut Plan,
    ) -> bool {
        let hidden = self.is_hidden(map);
        let flattened = self.flattens(map);
        let threaded = self.in_thread(map, erased);
        let drawn = map.contains_key("/AP");
        let paints = drawn && self.paints(map);
        let mut changed = (flattened || threaded) && self.erase(map, plan);
        let kind = self.subtype(map);
        plan.unflattened |= MARKUP.contains(&kind) && !flattened && !hidden && !threaded;
        // Sin una apariencia que pintar, qpdf la quitaría sin más. En los campos es lo normal
        // (una casilla sin marcar).
        let empty = kind != "/Widget" && drawn && !paints;
        if hidden || empty || NEVER_FLATTENED.contains(&kind) {
            plan.hidden |= hidden && !threaded && kind != "/Popup";
            if let Some(appearance) = map.remove("/AP") {
                map.insert(SHELF.to_owned(), appearance);
                plan.shelved = true;
                changed = true;
            }
        }
        changed
    }

    /// No se ve en pantalla: por sus marcas o porque su capa está apagada.
    pub(crate) fn is_hidden(&self, map: &Map<String, Value>) -> bool {
        let flags = map.get("/F").map(|v| self.resolve(v));
        flags.and_then(Value::as_i64).unwrap_or(0) & NOT_ON_SCREEN != 0
            || map
                .get("/OC")
                .is_some_and(|layer| !self.layer_visible(layer))
    }

    /// `true` si al abrir se dibuja la apariencia normal que toca.
    fn paints(&self, map: &Map<String, Value>) -> bool {
        let Some(normal) = map.get("/AP").and_then(|ap| self.resolve(ap).get("/N")) else {
            return false;
        };
        if self.is_stream(normal) {
            return true;
        }
        // Un diccionario de estados: manda `/AS`.
        map.get("/AS")
            .map(|v| self.resolve(v))
            .and_then(Value::as_str)
            .and_then(|state| self.resolve(normal).get(state))
            .is_some_and(|appearance| self.is_stream(appearance))
    }

    /// Si `layer` (un `/OCG` o un `/OCMD`) se ve al abrir. Lo que no se sabe calcular cuenta como
    /// oculto: así se queda como anotación y decide el visor.
    fn layer_visible(&self, layer: &Value) -> bool {
        let catalog = self.get(&self.trailer, "/Root");
        let properties = self.get(catalog, "/OCProperties");
        if properties.is_null() {
            // Sin configuración de capas, todo se ve.
            return true;
        }
        let defaults = self.get(properties, "/D");
        let listed = |key: &str, group: &Value| {
            self.get(defaults, key)
                .as_array()
                .is_some_and(|groups| groups.contains(group))
        };
        let on = |group: &Value| {
            let view = self.get(self.get(self.get(group, "/Usage"), "/View"), "/ViewState");
            view.as_str() != Some("/OFF")
                && if self.get(defaults, "/BaseState").as_str() == Some("/OFF") {
                    listed("/ON", group)
                } else {
                    !listed("/OFF", group)
                }
        };
        let resolved = self.resolve(layer);
        if resolved.get("/Type").and_then(Value::as_str) != Some("/OCMD") {
            return on(layer);
        }
        if resolved.get("/VE").is_some() {
            return false;
        }
        let groups: Vec<&Value> = match resolved.get("/OCGs") {
            Some(groups) => match self.resolve(groups).as_array() {
                Some(list) => list.iter().collect(),
                None => vec![groups],
            },
            None => Vec::new(),
        };
        if groups.is_empty() {
            return true;
        }
        let mut states = groups.into_iter().map(on);
        match self.get(resolved, "/P").as_str() {
            Some("/AllOn") => states.all(|on| on),
            Some("/AnyOff") => states.any(|on| !on),
            Some("/AllOff") => states.all(|on| !on),
            _ => states.any(|on| on),
        }
    }

    /// Los cambios que devuelven las apariencias guardadas.
    fn restored(&self) -> Map<String, Value> {
        fn restore(value: &mut Value) -> bool {
            let mut changed = false;
            match value {
                Value::Object(map) => {
                    if let Some(appearance) = map.remove(SHELF) {
                        map.insert("/AP".to_owned(), appearance);
                        changed = true;
                    }
                    for inner in map.values_mut() {
                        changed |= restore(inner);
                    }
                }
                Value::Array(items) => {
                    for inner in items {
                        changed |= restore(inner);
                    }
                }
                _ => {}
            }
            changed
        }
        self.all
            .iter()
            .filter_map(|(reference, value)| {
                let mut changed = value.clone()?;
                restore(&mut changed)
                    .then(|| (format!("obj:{reference}"), json!({ "value": changed })))
            })
            .collect()
    }
}

/// Un diccionario con pinta de anotación.
fn is_annotation(map: &Map<String, Value>) -> bool {
    map.contains_key("/Rect") && map.contains_key("/Subtype")
}

#[derive(Deserialize)]
struct Fields {
    acroform: FieldList,
}

#[derive(Deserialize)]
struct FieldList {
    fields: Vec<Field>,
}

#[derive(Deserialize)]
struct Field {
    fieldtype: String,
    value: Option<Value>,
    pageposfrom1: Option<i64>,
    annotation: Annotation,
}

#[derive(Deserialize)]
struct Annotation {
    object: Option<String>,
}

impl Field {
    /// Un texto o una lista con valor, en una página.
    fn has_value_on_a_page(&self) -> bool {
        let written = match &self.value {
            // `u:` y el texto, o `b:` y sus bytes.
            Some(Value::String(text)) => text.len() > 2,
            Some(Value::Array(items)) => !items.is_empty(),
            _ => false,
        };
        matches!(self.fieldtype.as_str(), "/Tx" | "/Ch")
            && written
            && self.pageposfrom1.is_some_and(|page| page > 0)
    }
}

/// Que ningún valor que se ve se pierda: todos tienen que haber quedado dibujados. Lo oculto no
/// importa: se queda como está.
fn check_drawn(job: &mut Job<'_>, source: &str, objects: &Objects) -> SpResult<()> {
    let lost = || {
        SpError::with_user_detail(
            ErrorCode::InvalidOutput,
            "No se pudieron dibujar todos los campos del formulario: no se generó ninguna copia.",
        )
    };
    let report = job
        .json::<Fields>(source, None, &["--json-key=acroform"])?
        .ok_or_else(lost)?;
    let all_drawn = report
        .acroform
        .fields
        .iter()
        .filter(|f| f.has_value_on_a_page())
        .all(|f| {
            let widget = f
                .annotation
                .object
                .as_ref()
                .and_then(|o| objects.all.get(o))
                .and_then(Option::as_ref)
                .and_then(Value::as_object);
            widget.is_some_and(|widget| {
                objects.is_hidden(widget)
                    || widget
                        .get("/AP")
                        .is_some_and(|ap| objects.resolve(ap).get("/N").is_some())
            })
        });
    if all_drawn { Ok(()) } else { Err(lost()) }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn objects(entries: Value) -> Objects {
        Objects::new(serde_json::from_value(json!([{}, entries])).unwrap())
    }

    #[test]
    fn layers_follow_the_default_configuration() {
        let doc = objects(json!({
            "trailer": { "value": { "/Root": "1 0 R" } },
            "obj:1 0 R": { "value": { "/OCProperties": {
                "/D": { "/BaseState": "/OFF", "/ON": "5 0 R" },
            } } },
            "obj:2 0 R": { "value": { "/Type": "/OCG" } },
            "obj:3 0 R": { "value": { "/Type": "/OCG" } },
            "obj:4 0 R": { "value": {
                "/Type": "/OCMD", "/OCGs": ["2 0 R", "3 0 R"], "/P": "/AllOff",
            } },
            "obj:5 0 R": { "value": ["2 0 R"] },
            "obj:6 0 R": { "value": { "/Type": "/OCMD", "/OCGs": "2 0 R" } },
            "obj:7 0 R": { "value": { "/Type": "/OCMD", "/VE": ["/Not", "3 0 R"] } },
        }));
        let visible = |reference: &str| doc.layer_visible(&json!(reference));

        assert!(visible("2 0 R"));
        assert!(!visible("3 0 R"));
        assert!(!visible("4 0 R"));
        assert!(visible("6 0 R"));
        assert!(!visible("7 0 R"));
    }

    #[test]
    fn shelving_and_restoring_are_inverse() {
        let doc = objects(json!({
            "trailer": { "value": {} },
            "obj:1 0 R": { "value": {
                "/NeedAppearances": true,
                "/Annots": [{ "/Subtype": "/Link", "/Rect": [0, 0, 1.5, 1], "/AP": "2 0 R" }],
            } },
            "obj:2 0 R": { "value": { "/N": "3 0 R" } },
            "obj:3 0 R": { "stream": {} },
        }));

        let plan = doc.plan();

        assert!(plan.shelved && !plan.hidden && !plan.comments);
        let changed = &plan.changes["obj:1 0 R"]["value"];
        assert_eq!(
            changed,
            &json!({
                "/Annots": [{ "/Subtype": "/Link", "/Rect": [0, 0, 1.5, 1], SHELF: "2 0 R" }],
            })
        );
        let back = objects(json!({
            "trailer": { "value": {} },
            "obj:9 0 R": { "value": changed },
        }))
        .restored();
        assert_eq!(back["obj:9 0 R"]["value"]["/Annots"][0]["/AP"], "2 0 R");
    }
}
