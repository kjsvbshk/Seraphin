//! Rellenar formularios (AcroForm).
//!
//! Comprobado con qpdf 12.4.2 y la PDFium incluida:
//! - PDFium dibuja las apariencias que faltan (no hace falta `/NeedAppearances`), con acentos y
//!   otros alfabetos, y no toca las que ya estaban; por eso a lo que cambia se le quita `/AP`;
//! - **los caracteres sin dibujo (emojis, uso privado, devanagari…) desaparecen sin error**, y con
//!   una fuente incrustada a la que le faltan letras se leen pero no se ven. Por eso cada texto
//!   escrito se vuelve a dibujar en una página aparte, sin límites de espacio, y se comprueba
//!   carácter a carácter que está y que tiene dibujo;
//! - el texto que no cabe en un campo de una línea se corta en la apariencia (el valor se guarda
//!   entero): se avisa y, si se va a aplanar, se rechaza;
//! - una lista dibuja desde `/TI`: se pone en la primera opción elegida para que se vea;
//! - una casilla sin apariencias recibe de PDFium los estados `Yes` y `Off`;
//! - un lector que entienda XFA enseñaría los valores de esa parte y no los nuevos: se quita.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use serde::Serialize;
use serde_json::{Map, Value, json};
use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TempWorkspace};
use sp_organize::{Qpdf, path_text};
use sp_pdf::{PageGlyph, PdfService};

use crate::deliver::Expected;
use crate::inspect::{self, Facts};
use crate::job::{Job, password_arg};
use crate::objects::{Objects, rewrite, unreviewable};
use crate::overlay;
use crate::winansi;

/// Un campo que se puede ver y, salvo que sea de solo lectura, rellenar.
#[derive(Clone, PartialEq, Serialize)]
pub struct Field {
    /// Nombre completo del campo.
    pub id: String,
    /// El texto de ayuda del campo o, si no tiene, su nombre.
    pub label: String,
    /// Página (base 1) donde se ve primero.
    pub page: u32,
    pub kind: FieldKind,
    /// Lo que tiene: vacío, un texto, `on` en una casilla marcada o las opciones elegidas.
    pub value: Vec<String>,
    pub read_only: bool,
}

/// A mano: el nombre y el valor son contenido del usuario.
impl std::fmt::Debug for Field {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Field")
            .field("page", &self.page)
            .field("read_only", &self.read_only)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FieldKind {
    Text {
        multiline: bool,
        max_len: Option<u32>,
    },
    Checkbox,
    Radio {
        options: Vec<String>,
    },
    Choice {
        /// Lo que se guarda.
        options: Vec<String>,
        /// Lo que se enseña de cada una.
        labels: Vec<String>,
        /// Admite también un texto propio.
        editable: bool,
        multi: bool,
    },
}

/// Valor de una casilla marcada.
const ON: &str = "on";
const OFF: &str = "/Off";
const READ_ONLY: i64 = 1;
const MULTILINE: i64 = 1 << 12;
const PASSWORD: i64 = 1 << 13;
const RADIO: i64 = 1 << 15;
const PUSH_BUTTON: i64 = 1 << 16;
const COMBO: i64 = 1 << 17;
const EDIT: i64 = 1 << 18;
const FILE_SELECT: i64 = 1 << 20;
const MULTI_SELECT: i64 = 1 << 21;
const RICH_TEXT: i64 = 1 << 25;

const MAX_FIELDS: usize = 5000;
const MAX_DEPTH: usize = 32;
/// Caracteres de un valor.
const MAX_VALUE: usize = 32_000;
/// Bytes de todos los valores juntos.
const MAX_TOTAL: usize = 1 << 20;
/// Campos que se nombran en un mensaje.
const NAMED: usize = 3;

const XFA: &str = "El formulario tenía una parte XFA: se ha quitado de la copia para que se vea lo que has escrito.";
const CALCULATED: &str =
    "El formulario tiene campos calculados que no se recalculan aquí: revisa totales y fechas.";
const COMPLEX: &str = "El texto árabe o de alfabetos de la India puede verse con las letras sin unir: revisa la copia.";
const FOREIGN: &str = "Algunos caracteres se dibujan con fuentes de este equipo que no van dentro del PDF: en otro equipo pueden verse distintos.";

struct Widget {
    reference: String,
    page: u32,
    visible: bool,
    /// Botones: el estado «marcado» y lo que significa.
    state: String,
    export: String,
    /// La fuente con la que se dibuja (de `/DA`).
    font: String,
}

/// Un campo terminal: lo que se lista y dónde se escribe.
struct Entry {
    field: Field,
    /// Objetos de campo que guardan el valor (varios si el nombre se repite).
    nodes: Vec<String>,
    widgets: Vec<Widget>,
    flags: i64,
    /// Guarda algo que no está en `field.value`: un flujo, o valores distintos según la copia del
    /// campo. No se puede comprobar que se siga viendo.
    unread: bool,
}

impl Entry {
    fn is_button(&self) -> bool {
        matches!(
            self.field.kind,
            FieldKind::Checkbox | FieldKind::Radio { .. }
        )
    }
}

struct Form {
    entries: Vec<Entry>,
    xfa: bool,
    calculated: bool,
    need_appearances: bool,
}

#[derive(Clone, Default)]
struct Inherited<'a> {
    name: String,
    kind: Option<&'a str>,
    flags: i64,
    value: Option<&'a Value>,
    options: Option<&'a Value>,
    max_len: Option<u32>,
    appearance: Option<&'a Value>,
}

/// Lo que significa en `PDFDocEncoding` cada byte de 0x18 a 0x1F y de 0x80 a 0xA0; el resto es
/// como Latin-1.
const DOC_LOW: &str = "˘ˇˆ˙˝˛˚˜";
const DOC_HIGH: &str = "•†‡…—–ƒ⁄‹›−‰„“”‘’‚™ﬁﬂŁŒŠŸŽıłœšž\u{fffd}€";

/// Los bytes de una cadena de texto de un PDF.
fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (pairs, _) = rest.as_chunks::<2>();
        let units = pairs.iter().map(|&p| u16::from_be_bytes(p));
        return char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let from = |table: &str, i: u8| table.chars().nth(usize::from(i));
    bytes
        .iter()
        .map(|&b| {
            match b {
                0x18..=0x1F => from(DOC_LOW, b - 0x18),
                0x80..=0xA0 => from(DOC_HIGH, b - 0x80),
                _ => None,
            }
            .unwrap_or_else(|| char::from(b))
        })
        .collect()
}

/// Una cadena de `qpdf --json`: `u:texto` o `b:hex`.
pub(crate) fn text(value: &Value) -> Option<String> {
    let s = value.as_str()?;
    if let Some(t) = s.strip_prefix("u:") {
        return Some(t.to_owned());
    }
    let hex = s.strip_prefix("b:")?;
    let bytes: Option<Vec<u8>> = (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok())
        .collect();
    Some(decode(&bytes?))
}

fn unix_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// El nombre de la fuente de una cadena `/DA` (`/Helv 12 Tf 0 g`).
fn font_of(appearance: &str) -> Option<&str> {
    let tokens: Vec<&str> = appearance.split_whitespace().collect();
    let at = tokens.iter().position(|&t| t == "Tf")?;
    let font = tokens.get(at.checked_sub(2)?)?;
    font.starts_with('/').then_some(*font)
}

struct Walk<'a> {
    objects: &'a Objects,
    /// Widget → página (base 1).
    pages: HashMap<&'a str, u32>,
    seen: HashSet<&'a str>,
    entries: Vec<Entry>,
    by_name: HashMap<String, usize>,
}

impl<'a> Walk<'a> {
    fn get(&self, value: &'a Value, key: &str) -> &'a Value {
        self.objects.get(value, key)
    }

    fn node(&mut self, item: &'a Value, from: &Inherited<'a>, depth: usize) -> SpResult<()> {
        let Some(reference) = item.as_str() else {
            return Ok(());
        };
        if depth > MAX_DEPTH || !self.seen.insert(reference) {
            return Ok(());
        }
        if self.seen.len() > MAX_FIELDS {
            return Err(SpError::with_user_detail(
                ErrorCode::TooLarge,
                "El formulario tiene demasiados campos.",
            ));
        }
        let dict = self.objects.resolve(item);
        let mut here = from.clone();
        if let Some(part) = text(self.get(dict, "/T")) {
            if !here.name.is_empty() {
                here.name.push('.');
            }
            here.name.push_str(&part);
        }
        here.kind = self.get(dict, "/FT").as_str().or(here.kind);
        here.flags = self.get(dict, "/Ff").as_i64().unwrap_or(here.flags);
        let own = |key: &str| Some(self.get(dict, key)).filter(|v| !v.is_null());
        // `/V` sin resolver: puede ser un flujo.
        here.value = dict.get("/V").or(here.value);
        here.options = own("/Opt").or(here.options);
        here.max_len = own("/MaxLen")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .or(here.max_len);
        here.appearance = own("/DA").or(here.appearance);

        let kids = self.get(dict, "/Kids").as_array();
        let (fields, mut widgets): (Vec<&Value>, Vec<&Value>) = kids
            .into_iter()
            .flatten()
            .partition(|kid| !self.get(kid, "/T").is_null() || !self.get(kid, "/Kids").is_null());
        if kids.is_none() {
            widgets.push(item);
        }
        for kid in fields {
            self.node(kid, &here, depth + 1)?;
        }
        self.terminal(reference, &here, &widgets);
        Ok(())
    }

    fn terminal(&mut self, reference: &str, here: &Inherited<'a>, kids: &[&'a Value]) {
        let flags = here.flags;
        let kind = match here.kind {
            Some(k @ "/Tx") if flags & (PASSWORD | FILE_SELECT) == 0 => k,
            Some(k @ "/Btn") if flags & PUSH_BUTTON == 0 => k,
            Some(k @ "/Ch") => k,
            // Firmas, botones de acción y campos de contraseña o de archivo.
            _ => return,
        };
        let options = self.options(here.options);
        let mut widgets = Vec::new();
        for (index, kid) in kids.iter().enumerate() {
            let Some(widget) = kid.as_str() else { continue };
            let Some(&page) = self.pages.get(widget) else {
                continue;
            };
            let dict = self.objects.resolve(kid);
            let visible = dict
                .as_object()
                .is_some_and(|map| !self.objects.is_hidden(map));
            let (mut state, mut export) = (String::new(), String::new());
            if kind == "/Btn" {
                let normal = self.get(self.get(dict, "/AP"), "/N").as_object();
                state = normal
                    .and_then(|states| states.keys().find(|k| *k != OFF))
                    .cloned()
                    // Sin apariencias, PDFium crea `Yes`.
                    .unwrap_or_else(|| "/Yes".to_owned());
                export = options
                    .get(index)
                    .map_or_else(|| state.trim_start_matches('/').to_owned(), |o| o.0.clone());
            }
            let own = Some(self.get(dict, "/DA")).filter(|v| !v.is_null());
            let font = own
                .or(here.appearance)
                .and_then(text)
                .and_then(|da| font_of(&da).map(str::to_owned))
                .unwrap_or_else(|| "/Helv".to_owned());
            widgets.push(Widget {
                reference: widget.to_owned(),
                page,
                visible,
                state,
                export,
                font,
            });
        }
        // Lo que no está en ninguna página no se puede rellenar a la vista.
        if widgets.is_empty() {
            return;
        }

        let name = if here.name.is_empty() {
            format!("#{reference}")
        } else {
            here.name.clone()
        };
        let mut unread = false;
        let mut read_only = flags & READ_ONLY != 0;
        let value = here.value;
        let (field_kind, value) = match kind {
            "/Tx" => {
                // Un valor guardado como flujo no se puede leer: se deja como está.
                unread = value.is_some_and(|v| self.objects.is_stream(v));
                read_only |= unread;
                let value = value
                    .and_then(|v| text(self.objects.resolve(v)))
                    .map(|t| unix_lines(&t));
                (
                    FieldKind::Text {
                        multiline: flags & MULTILINE != 0,
                        max_len: here.max_len.filter(|&n| n > 0),
                    },
                    value.filter(|t| !t.is_empty()).into_iter().collect(),
                )
            }
            "/Ch" => {
                let selected: Vec<String> = match value.map(|v| self.objects.resolve(v)) {
                    Some(Value::Array(items)) => items
                        .iter()
                        .filter_map(|v| text(self.objects.resolve(v)))
                        .collect(),
                    Some(v) => text(v).into_iter().collect(),
                    None => Vec::new(),
                };
                let (options, labels): (Vec<String>, Vec<String>) = options.into_iter().unzip();
                let value = selected
                    .into_iter()
                    .filter(|v| !v.is_empty() || options.contains(v))
                    .collect();
                (
                    FieldKind::Choice {
                        options,
                        labels,
                        editable: flags & COMBO != 0 && flags & EDIT != 0,
                        multi: flags & COMBO == 0 && flags & MULTI_SELECT != 0,
                    },
                    value,
                )
            }
            _ => button(value.and_then(Value::as_str), flags, &widgets),
        };
        if let Some(&at) = self.by_name.get(&name) {
            let entry = &mut self.entries[at];
            entry.unread |= unread || entry.field.value != value;
            // Si no son iguales (tipo, opciones, largo…), no hay un valor que valga para todas.
            entry.field.read_only |= read_only
                || entry.field.kind != field_kind
                || (entry.flags ^ flags) & !READ_ONLY != 0;
            entry.nodes.push(reference.to_owned());
            entry.widgets.extend(widgets);
            return;
        }
        let label = text(self.get(self.objects.resolve_ref(reference), "/TU"))
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| name.clone());
        self.by_name.insert(name.clone(), self.entries.len());
        self.entries.push(Entry {
            field: Field {
                id: name,
                label,
                page: 0,
                kind: field_kind,
                value,
                read_only,
            },
            nodes: vec![reference.to_owned()],
            widgets,
            flags,
            unread,
        });
    }

    /// `/Opt` como pares (guardado, mostrado).
    fn options(&self, options: Option<&'a Value>) -> Vec<(String, String)> {
        let Some(items) = options.and_then(|o| self.objects.resolve(o).as_array()) else {
            return Vec::new();
        };
        items
            .iter()
            .map(|item| {
                let item = self.objects.resolve(item);
                let pair = item.as_array().and_then(|pair| {
                    let at = |i: usize| pair.get(i).and_then(|v| text(self.objects.resolve(v)));
                    Some((at(0)?, at(1)?))
                });
                pair.unwrap_or_else(|| {
                    let one = text(item).unwrap_or_default();
                    (one.clone(), one)
                })
            })
            .collect()
    }
}

/// Casilla u opciones, y lo que tiene marcado.
fn button(value: Option<&str>, flags: i64, widgets: &[Widget]) -> (FieldKind, Vec<String>) {
    let mut options: Vec<String> = Vec::new();
    for widget in widgets {
        if !options.contains(&widget.export) {
            options.push(widget.export.clone());
        }
    }
    let chosen = value
        .filter(|v| *v != OFF)
        .and_then(|v| widgets.iter().find(|w| w.state == v))
        .map(|w| w.export.clone());
    // Varias casillas con significados distintos se excluyen entre sí, como las opciones.
    if flags & RADIO == 0 && options.len() <= 1 {
        let value = chosen.map(|_| ON.to_owned()).into_iter().collect();
        (FieldKind::Checkbox, value)
    } else {
        (FieldKind::Radio { options }, chosen.into_iter().collect())
    }
}

/// # Errors
/// `Unsupported` si es un XFA dinámico (sus páginas no tienen lo que lleva el formulario);
/// `TooLarge`.
fn read_form(objects: &Objects, pages: &[String]) -> SpResult<Form> {
    let catalog = objects.get(&objects.trailer, "/Root");
    let form = objects.get(catalog, "/AcroForm");
    let roots = objects.get(form, "/Fields").as_array();
    let xfa = !objects.get(form, "/XFA").is_null();
    if xfa
        && (roots.is_none_or(Vec::is_empty)
            || objects.get(catalog, "/NeedsRendering") == &Value::Bool(true))
    {
        return Err(SpError::with_user_detail(
            ErrorCode::Unsupported,
            "Es un formulario XFA dinámico: Seraphin no puede rellenarlo.",
        ));
    }
    let mut on_page = HashMap::new();
    for (number, reference) in (1_u32..).zip(pages) {
        let page = objects.resolve_ref(reference);
        for annot in objects
            .get(page, "/Annots")
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some(annot) = annot.as_str() {
                on_page.entry(annot).or_insert(number);
            }
        }
    }
    let mut walk = Walk {
        objects,
        pages: on_page,
        seen: HashSet::new(),
        entries: Vec::new(),
        by_name: HashMap::new(),
    };
    let top = Inherited {
        // Lo usan los campos que no traen el suyo.
        appearance: Some(objects.get(form, "/DA")).filter(|v| !v.is_null()),
        ..Inherited::default()
    };
    for root in roots.into_iter().flatten() {
        walk.node(root, &top, 0)?;
    }
    // En el orden en que se leen: por página, de arriba abajo y de izquierda a derecha.
    let mut placed: Vec<((u32, f64, f64), Entry)> = walk
        .entries
        .into_iter()
        .filter_map(|mut entry| {
            let place = entry
                .widgets
                .iter()
                .filter(|w| w.visible)
                .map(|w| {
                    let widget = objects.resolve_ref(&w.reference);
                    let rect = overlay::rectangle(objects, objects.get(widget, "/Rect"))
                        .unwrap_or_default();
                    (w.page, -rect[3], rect[0])
                })
                .min_by(order)?;
            entry.field.page = place.0;
            Some((place, entry))
        })
        .collect();
    placed.sort_by(|a, b| order(&a.0, &b.0));
    Ok(Form {
        entries: placed.into_iter().map(|(_, entry)| entry).collect(),
        xfa,
        calculated: objects
            .get(form, "/CO")
            .as_array()
            .is_some_and(|list| !list.is_empty()),
        need_appearances: objects.get(form, "/NeedAppearances") == &Value::Bool(true),
    })
}

fn order(a: &(u32, f64, f64), b: &(u32, f64, f64)) -> std::cmp::Ordering {
    a.0.cmp(&b.0)
        .then(a.1.total_cmp(&b.1))
        .then(a.2.total_cmp(&b.2))
}

fn load(job: &mut Job<'_>, source: &str, password: Option<&str>) -> SpResult<(Objects, Form)> {
    let (objects, pages) = overlay::read(job, source, password)?;
    let form = read_form(&objects, &pages)?;
    Ok((objects, form))
}

/// Los campos de `path` (vacío si no tiene formulario). No se listan firmas, botones de acción,
/// campos de contraseña o de archivo ni los que no se ven.
///
/// # Errors
/// `Password` si falta la contraseña o no vale; `Unsupported` si es un XFA dinámico; `TooLarge`;
/// `InvalidOutput` si no se puede leer su estructura; los de [`Qpdf::run`]. Ningún error lleva
/// valores ni rutas.
pub fn list_fields(
    qpdf: &Qpdf,
    path: &Path,
    password: Option<&str>,
    ctx: &JobCtx,
) -> SpResult<Vec<Field>> {
    let given = crate::secure::given_password(password)?;
    let source = crate::canonical(path)?;
    let facts = inspect::inspect(qpdf, &source, given, ctx)?;
    let mut job = Job {
        qpdf,
        ctx,
        work: TempWorkspace::new("sp-docops")?,
        warned: facts.warned,
    };
    let (_, form) = load(&mut job, path_text(&source)?, facts.opening_password(given))?;
    Ok(form.entries.into_iter().map(|e| e.field).collect())
}

fn refuse(why: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

/// Lo que se puede rechazar sin abrir el archivo.
pub(crate) fn check(values: &BTreeMap<String, Vec<String>>, flatten: bool) -> SpResult<()> {
    if values.is_empty() && !flatten {
        return Err(refuse("No has cambiado ningún campo."));
    }
    let total: usize = values
        .iter()
        .map(|(id, v)| id.len() + v.iter().map(String::len).sum::<usize>())
        .sum();
    if values.len() > MAX_FIELDS || total > MAX_TOTAL {
        return Err(SpError::with_user_detail(
            ErrorCode::TooLarge,
            "Hay demasiado texto para un formulario.",
        ));
    }
    Ok(())
}

/// El campo dicho en un mensaje: su etiqueta, recortada. Nunca su valor.
fn named(field: &Field) -> String {
    let mut chars = field.label.chars().filter(|c| !c.is_control());
    let mut label: String = chars.by_ref().take(60).collect();
    if chars.next().is_some() {
        label.push('…');
    }
    format!("«{label}»")
}

fn several(names: &BTreeSet<String>) -> String {
    let mut text = names
        .iter()
        .take(NAMED)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > NAMED {
        text.push_str(&format!(" y {} más", names.len() - NAMED));
    }
    text
}

/// El valor tal como quedará en el campo (como lo devolvería [`list_fields`]).
///
/// # Errors
/// `Unsupported` si el campo no admite eso.
fn normalize(field: &Field, given: &[String]) -> SpResult<Vec<String>> {
    let name = named(field);
    if field.read_only {
        return Err(refuse(format!("El campo {name} es de solo lectura.")));
    }
    let one = || {
        if given.len() > 1 {
            Err(refuse(format!("El campo {name} admite un solo valor.")))
        } else {
            Ok(given.first())
        }
    };
    let missing = || refuse(format!("El campo {name} no tiene esa opción."));
    let written = |raw: &str, multiline: bool| {
        let text = unix_lines(raw);
        if !multiline && text.contains('\n') {
            return Err(refuse(format!("El campo {name} es de una sola línea.")));
        }
        if text.chars().any(|c| c.is_control() && c != '\n') {
            return Err(refuse(format!(
                "El texto de {name} tiene caracteres que no se pueden escribir."
            )));
        }
        if text.chars().count() > MAX_VALUE {
            return Err(refuse(format!("El texto de {name} es demasiado largo.")));
        }
        Ok(text)
    };
    match &field.kind {
        FieldKind::Text { multiline, max_len } => {
            let Some(raw) = one()? else {
                return Ok(Vec::new());
            };
            let text = written(raw, *multiline)?;
            if let Some(max) = *max_len
                && text.chars().count() > max as usize
            {
                return Err(refuse(format!(
                    "El campo {name} admite como mucho {max} caracteres."
                )));
            }
            Ok(Some(text).filter(|t| !t.is_empty()).into_iter().collect())
        }
        FieldKind::Checkbox => match one()? {
            None => Ok(Vec::new()),
            Some(v) if v == ON => Ok(vec![v.clone()]),
            Some(_) => Err(missing()),
        },
        FieldKind::Radio { options } => match one()? {
            None => Ok(Vec::new()),
            Some(v) if options.contains(v) => Ok(vec![v.clone()]),
            Some(_) => Err(missing()),
        },
        FieldKind::Choice {
            options,
            editable,
            multi: false,
            ..
        } => match one()? {
            // Con una opción `""`, dejarlo sin elegir es elegirla: es lo que se ve.
            None => Ok(options
                .iter()
                .find(|o| o.is_empty())
                .cloned()
                .into_iter()
                .collect()),
            Some(v) if options.contains(v) => Ok(vec![v.clone()]),
            Some(v) if v.is_empty() => Ok(Vec::new()),
            Some(v) if *editable => Ok(vec![written(v, false)?]),
            Some(_) => Err(missing()),
        },
        FieldKind::Choice { options, .. } => {
            if given.iter().any(|v| !options.contains(v)) {
                return Err(missing());
            }
            // En el orden de las opciones y sin repetidas.
            let mut chosen: Vec<String> = Vec::new();
            for option in options {
                if given.contains(option) && !chosen.contains(option) {
                    chosen.push(option.clone());
                }
            }
            Ok(chosen)
        }
    }
}

/// Copias de los diccionarios que cambian, para `--update-from-json`.
struct Changes<'a> {
    objects: &'a Objects,
    dicts: BTreeMap<String, Map<String, Value>>,
}

impl<'a> Changes<'a> {
    fn new(objects: &'a Objects) -> Self {
        Self {
            objects,
            dicts: BTreeMap::new(),
        }
    }

    fn dict(&mut self, reference: &str) -> SpResult<&mut Map<String, Value>> {
        if !self.dicts.contains_key(reference) {
            let map = self
                .objects
                .resolve_ref(reference)
                .as_object()
                .ok_or_else(unreviewable)?;
            self.dicts.insert(reference.to_owned(), map.clone());
        }
        self.dicts.get_mut(reference).ok_or_else(unreviewable)
    }

    /// Quita `keys` del diccionario del formulario, sea un objeto aparte o esté en el catálogo.
    fn remove_from_form(&mut self, keys: &[&str]) -> SpResult<()> {
        let catalog = self.objects.trailer["/Root"]
            .as_str()
            .ok_or_else(unreviewable)?;
        match self.objects.resolve_ref(catalog).get("/AcroForm") {
            Some(Value::String(reference)) => {
                let map = self.dict(reference)?;
                for key in keys {
                    map.remove(*key);
                }
            }
            Some(_) => {
                let map = self.dict(catalog)?;
                if let Some(form) = map.get_mut("/AcroForm").and_then(Value::as_object_mut) {
                    for key in keys {
                        form.remove(*key);
                    }
                }
            }
            None => {}
        }
        Ok(())
    }

    fn finish(self) -> Map<String, Value> {
        self.dicts
            .into_iter()
            .map(|(reference, map)| (format!("obj:{reference}"), json!({ "value": map })))
            .collect()
    }
}

fn pdf_text(text: &str) -> Value {
    Value::String(format!("u:{}", text.replace('\n', "\r")))
}

/// Escribe `value` (ya normalizado) en el campo.
fn write(changes: &mut Changes<'_>, entry: &Entry, value: &[String]) -> SpResult<()> {
    if entry.is_button() {
        return write_button(changes, entry, value);
    }
    let kind = &entry.field.kind;
    let pdf = match kind {
        FieldKind::Choice { multi: true, .. } if value.len() > 1 => {
            Value::Array(value.iter().map(|v| pdf_text(v)).collect())
        }
        _ => pdf_text(value.first().map_or("", String::as_str)),
    };
    let mut indices: Vec<usize> = match kind {
        FieldKind::Choice { options, .. } => value
            .iter()
            .filter_map(|v| options.iter().position(|o| o == v))
            .collect(),
        _ => Vec::new(),
    };
    indices.sort_unstable();
    for widget in &entry.widgets {
        let map = changes.dict(&widget.reference)?;
        // PDFium la dibuja de nuevo.
        map.remove("/AP");
        if !entry.nodes.contains(&widget.reference) {
            map.remove("/V");
            map.remove("/I");
        }
    }
    // En una lista de varias, `""` puede ser una opción: no elegir ninguna es una selección vacía.
    let pdf = match kind {
        FieldKind::Choice {
            options,
            multi: true,
            ..
        } if value.is_empty() && options.iter().any(String::is_empty) => json!([]),
        _ => pdf,
    };
    for node in &entry.nodes {
        let map = changes.dict(node)?;
        map.insert("/V".to_owned(), pdf.clone());
        // El texto con formato mandaría sobre el nuevo.
        map.remove("/RV");
        if matches!(kind, FieldKind::Text { .. }) && entry.flags & RICH_TEXT != 0 {
            map.insert("/Ff".to_owned(), json!(entry.flags & !RICH_TEXT));
        }
        if matches!(kind, FieldKind::Choice { .. }) {
            map.remove("/I");
            if !indices.is_empty() {
                map.insert("/I".to_owned(), json!(indices));
            }
            if entry.flags & COMBO == 0 {
                map.insert(
                    "/TI".to_owned(),
                    json!(indices.first().copied().unwrap_or(0)),
                );
            }
        }
    }
    Ok(())
}

fn write_button(changes: &mut Changes<'_>, entry: &Entry, value: &[String]) -> SpResult<()> {
    let checkbox = entry.field.kind == FieldKind::Checkbox;
    let state = value
        .first()
        .and_then(|v| entry.widgets.iter().find(|w| checkbox || w.export == *v))
        .map_or_else(|| OFF.to_owned(), |w| w.state.clone());
    for node in &entry.nodes {
        changes.dict(node)?.insert("/V".to_owned(), json!(state));
    }
    for widget in &entry.widgets {
        let on = state != OFF && widget.state == state;
        if on {
            let objects = changes.objects;
            let dict = objects.resolve_ref(&widget.reference);
            let normal = objects.get(objects.get(dict, "/AP"), "/N");
            let drawable =
                normal.is_null() || normal.get(&state).is_some_and(|s| objects.is_stream(s));
            if !drawable {
                return Err(refuse(format!(
                    "El campo {} no tiene dibujo para esa marca: no se puede rellenar.",
                    named(&entry.field)
                )));
            }
        }
        let map = changes.dict(&widget.reference)?;
        map.insert(
            "/AS".to_owned(),
            json!(if on { state.as_str() } else { OFF }),
        );
        if !entry.nodes.contains(&widget.reference) {
            map.remove("/V");
        }
    }
    Ok(())
}

/// Lo que un campo de texto o lista enseña con `value`.
fn shown(field: &Field, value: &[String]) -> Vec<String> {
    match &field.kind {
        FieldKind::Checkbox | FieldKind::Radio { .. } => Vec::new(),
        FieldKind::Text { .. } => value.to_vec(),
        FieldKind::Choice {
            options, labels, ..
        } => value
            .iter()
            .map(|v| {
                options
                    .iter()
                    .position(|o| o == v)
                    .and_then(|i| labels.get(i))
                    .unwrap_or(v)
                    .clone()
            })
            .collect(),
    }
}

/// Los caracteres que tienen que verse: sin espacios ni marcas invisibles.
fn visible_chars(text: impl Iterator<Item = char>) -> impl Iterator<Item = char> {
    text.flat_map(|c| {
        // PDFium separa las ligaduras al leerlas, y así lee el guion al final de una línea.
        let read = match c {
            'ﬀ' => "ff",
            'ﬁ' => "fi",
            'ﬂ' => "fl",
            'ﬃ' => "ffi",
            'ﬄ' => "ffl",
            'ﬅ' | 'ﬆ' => "st",
            '\u{2}' => "-",
            _ => "",
        };
        let own = read.is_empty().then_some(c);
        read.chars().chain(own)
    })
    .filter(|&c| {
        !(c.is_whitespace()
            || c.is_control()
            || matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                    | '\u{2060}' | '\u{feff}' | '\u{fe00}'..='\u{fe0f}'))
    })
}

/// `true` si cada carácter de `wanted` está entre los `glyphs` que se ven, tantas veces como haga
/// falta.
fn all_there<'a>(wanted: &[String], glyphs: impl Iterator<Item = &'a PageGlyph>) -> bool {
    let mut found: HashMap<char, usize> = HashMap::new();
    for c in visible_chars(glyphs.filter(|g| !g.blank).map(|g| g.ch)) {
        *found.entry(c).or_default() += 1;
    }
    visible_chars(wanted.iter().flat_map(|t| t.chars())).all(|c| match found.get_mut(&c) {
        Some(left) if *left > 0 => {
            *left -= 1;
            true
        }
        _ => false,
    })
}

/// Un widget que hay que mirar y lo que tiene que enseñar.
struct Target<'a> {
    id: &'a str,
    name: String,
    /// Cuál de los widgets del campo.
    at: usize,
    wanted: Vec<String>,
}

/// Los widgets a la vista que tienen que enseñar `value`.
fn targets<'a>(entry: &'a Entry, value: &[String]) -> Vec<Target<'a>> {
    let wanted = shown(&entry.field, value);
    if visible_chars(wanted.iter().flat_map(|t| t.chars()))
        .next()
        .is_none()
    {
        return Vec::new();
    }
    entry
        .widgets
        .iter()
        .enumerate()
        .filter(|(_, w)| w.visible)
        .map(|(at, _)| Target {
            id: &entry.field.id,
            name: named(&entry.field),
            at,
            wanted: wanted.clone(),
        })
        .collect()
}

/// Qué se quiere saber de lo dibujado.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    /// Si la fuente del campo tiene cada carácter: se redibuja con todo el sitio del mundo.
    Characters,
    /// Si cabe: la apariencia tal como está, contando solo lo que cae dentro del campo.
    Fit,
}

/// Lado de la zona en la que se redibuja para [`Look::Characters`].
const ROOM: [f64; 4] = [0.0, 0.0, 3000.0, 14000.0];

/// Los campos de `targets` cuyos widgets no enseñan todo lo que deben.
///
/// Hace una copia de `source` (sin cifrar) con una página por widget y nada más en ella, y la
/// aplana: el texto de cada página es lo que dibuja ese widget.
fn lacking(
    job: &mut Job<'_>,
    pdfium: &PdfService,
    source: &str,
    targets: &[Target<'_>],
    look: Look,
) -> SpResult<BTreeSet<String>> {
    let mut lacking = BTreeSet::new();
    if targets.is_empty() {
        return Ok(lacking);
    }
    // Las referencias pueden haber cambiado al reescribir: se buscan por nombre y posición.
    let (objects, pages) = overlay::read(job, source, None)?;
    let form = read_form(&objects, &pages)?;
    let by_name: HashMap<&str, &Entry> = form
        .entries
        .iter()
        .map(|e| (e.field.id.as_str(), e))
        .collect();
    let mut changes = Changes::new(&objects);
    let mut next = objects.next_id();
    let tree = format!("{next} 0 R");
    let mut kids = Vec::new();
    let mut added = Map::new();
    // Dónde está cada widget y si es una lista (enseña también lo no elegido).
    let mut places = Vec::new();
    for target in targets {
        let entry = by_name.get(target.id).ok_or_else(unreviewable)?;
        let widget = entry.widgets.get(target.at).ok_or_else(unreviewable)?;
        let rect = {
            let dict = objects.resolve_ref(&widget.reference);
            overlay::rectangle(&objects, objects.get(dict, "/Rect")).ok_or_else(unreviewable)?
        };
        let media = {
            let number = usize::try_from(widget.page).map_err(|_| unreviewable())?;
            let reference = number.checked_sub(1).and_then(|i| pages.get(i));
            let original = objects.resolve_ref(reference.ok_or_else(unreviewable)?);
            let media = overlay::inherited(&objects, original, "/MediaBox");
            overlay::rectangle(&objects, media).ok_or_else(unreviewable)?
        };
        places.push((
            rect,
            matches!(entry.field.kind, FieldKind::Choice { .. }) && entry.flags & COMBO == 0,
        ));
        next += 1;
        let page = format!("{next} 0 R");
        let appearance = json!(format!("u:{} 10 Tf 0 g", widget.font));
        let map = changes.dict(&widget.reference)?;
        map.insert("/P".to_owned(), json!(page));
        map.insert("/F".to_owned(), json!(4));
        map.remove("/OC");
        if look == Look::Characters {
            for key in ["/AP", "/MK", "/Q", "/BS", "/Border", "/DS", "/AS"] {
                map.remove(key);
            }
            map.insert("/Rect".to_owned(), json!(ROOM));
            map.insert("/DA".to_owned(), appearance.clone());
            for node in &entry.nodes {
                let map = changes.dict(node)?;
                map.insert("/FT".to_owned(), json!("/Tx"));
                map.insert("/Ff".to_owned(), json!(MULTILINE));
                map.insert("/V".to_owned(), pdf_text(&target.wanted.join("\n")));
                map.insert("/DA".to_owned(), appearance.clone());
                for key in ["/Opt", "/I", "/TI", "/MaxLen", "/Q", "/RV", "/DS"] {
                    map.remove(key);
                }
            }
        }
        let size = if look == Look::Characters {
            ROOM
        } else {
            media
        };
        added.insert(
            format!("obj:{page}"),
            json!({ "value": {
                "/Type": "/Page", "/Parent": tree, "/MediaBox": size,
                "/Resources": {}, "/Annots": [widget.reference],
            } }),
        );
        kids.push(Value::String(page));
    }
    added.insert(
        format!("obj:{tree}"),
        json!({ "value": { "/Type": "/Pages", "/Count": kids.len(), "/Kids": kids } }),
    );
    let catalog = objects.trailer["/Root"].as_str().ok_or_else(unreviewable)?;
    changes
        .dict(catalog)?
        .insert("/Pages".to_owned(), json!(tree));
    changes.remove_from_form(&["/NeedAppearances", "/XFA"])?;
    let mut all = changes.finish();
    all.extend(added);

    let prepared = job.work.path().join("prueba.pdf");
    let redrawn = job.work.path().join("prueba-dibujada.pdf");
    let flat = job.work.path().join("prueba-plana.pdf");
    rewrite(job, source, None, objects.update(all), &[], &prepared)?;
    let ctx = job.ctx;
    let input = if look == Look::Characters {
        pdfium.redraw_form_fields(&prepared, &redrawn, &|| ctx.check())?;
        &redrawn
    } else {
        &prepared
    };
    let options = ["--flatten-annotations=all".to_owned()];
    rewrite(job, path_text(input)?, None, None, &options, &flat)?;
    let glyphs = pdfium.page_glyphs(&flat, &|| ctx.check())?;
    // Llevan lo escrito: si no se pueden borrar, se van con el temporal.
    for path in [&prepared, &redrawn, &flat] {
        let _ = std::fs::remove_file(path);
    }
    if glyphs.len() != targets.len() {
        return Err(unreviewable());
    }

    for ((target, glyphs), (rect, list)) in targets.iter().zip(&glyphs).zip(places) {
        let inside = |g: &&PageGlyph| {
            let (x, y) = (f64::from(g.center.0), f64::from(g.center.1));
            x >= rect[0] - 1.0 && x <= rect[2] + 1.0 && y >= rect[1] - 1.0 && y <= rect[3] + 1.0
        };
        let complete = match look {
            Look::Characters => all_there(&target.wanted, glyphs.iter()),
            // Cada opción elegida, seguida (o al revés: escritura de derecha a izquierda).
            Look::Fit if list => {
                let seen: String =
                    visible_chars(glyphs.iter().filter(inside).map(|g| g.ch)).collect();
                target.wanted.iter().all(|label| {
                    let label: String = visible_chars(label.chars()).collect();
                    let reversed: String = label.chars().rev().collect();
                    seen.contains(&label) || seen.contains(&reversed)
                })
            }
            Look::Fit => all_there(&target.wanted, glyphs.iter().filter(inside)),
        };
        if !complete {
            lacking.insert(target.name.clone());
        }
    }
    Ok(lacking)
}

/// Que lo que no se ha tocado se siga viendo en `drawn`. Al aplanar, lo que PDFium ha tenido que
/// dibujar y no puede, se rechaza; lo que ya en el original no se veía entero, se avisa.
fn check_untouched(
    job: &mut Job<'_>,
    pdfium: &PdfService,
    drawn: &str,
    (objects, form): (&Objects, &Form),
    untouched: &[&Entry],
    flatten: bool,
    notices: &mut Vec<String>,
) -> SpResult<()> {
    // Con su propia apariencia (y sin pedir otra), en la copia se ve lo mismo que en el original.
    let kept = |entry: &Entry| {
        !form.need_appearances
            && entry.widgets.iter().filter(|w| w.visible).all(|w| {
                let dict = objects.resolve_ref(&w.reference);
                objects.get(dict, "/AP").get("/N").is_some()
            })
    };
    let all: Vec<Target<'_>> = untouched
        .iter()
        .flat_map(|e| targets(e, &e.field.value))
        .collect();
    let redrawn: Vec<Target<'_>> = untouched
        .iter()
        .filter(|e| !kept(e))
        .flat_map(|e| targets(e, &e.field.value))
        .collect();
    let lost = lacking(job, pdfium, drawn, &redrawn, Look::Characters)?;
    if !lost.is_empty() {
        if flatten {
            return Err(refuse(format!(
                "En {}, que no has cambiado, hay caracteres que no se pueden dibujar y al aplanar se perderían: cámbialos o desactiva el aplanado.",
                several(&lost)
            )));
        }
        notices.push(format!(
            "En {}, que no has cambiado, hay caracteres que la copia no enseña.",
            several(&lost)
        ));
    }
    let mut cut = lacking(job, pdfium, drawn, &all, Look::Fit)?;
    cut.retain(|name| !lost.contains(name));
    if !cut.is_empty() {
        notices.push(if flatten {
            format!(
                "En {}, que no has cambiado, el texto ya no se veía entero: al aplanar, lo que no se ve se pierde.",
                several(&cut)
            )
        } else {
            format!(
                "En {}, que no has cambiado, el texto no se ve entero en la copia.",
                several(&cut)
            )
        });
    }
    let unread: BTreeSet<String> = untouched
        .iter()
        .filter(|e| flatten && e.unread)
        .map(|e| named(&e.field))
        .collect();
    if !unread.is_empty() {
        notices.push(format!(
            "No se ha podido comprobar {}: revisa que se vea en la copia aplanada.",
            several(&unread)
        ));
    }
    Ok(())
}

/// Que la copia, releída, tenga cada valor pedido y cada widget a la vista lo pueda enseñar.
fn verify(
    job: &mut Job<'_>,
    out: &str,
    password: Option<&str>,
    wanted: &BTreeMap<&str, Vec<String>>,
) -> SpResult<()> {
    let wrong = || {
        SpError::with_user_detail(
            ErrorCode::InvalidOutput,
            "No se pudieron guardar todos los valores: no se generó ninguna copia.",
        )
    };
    let (objects, form) = load(job, out, password)?;
    for (id, value) in wanted {
        let entry = form
            .entries
            .iter()
            .find(|e| e.field.id == *id)
            .ok_or_else(wrong)?;
        if entry.field.value != *value {
            return Err(wrong());
        }
        let mut held = entry
            .nodes
            .iter()
            .map(|node| objects.get(objects.resolve_ref(node), "/V"));
        let first = held.next().ok_or_else(wrong)?;
        if held.any(|other| other != first) {
            return Err(wrong());
        }
        let stored = first.as_str();
        for widget in entry.widgets.iter().filter(|w| w.visible) {
            let dict = objects.resolve_ref(&widget.reference);
            let normal = objects.get(objects.get(dict, "/AP"), "/N");
            let fine = if entry.is_button() {
                let on = !value.is_empty() && stored == Some(widget.state.as_str());
                let state = if on { widget.state.as_str() } else { OFF };
                objects.get(dict, "/AS").as_str() == Some(state)
                    && (!on || normal.get(state).is_some_and(|s| objects.is_stream(s)))
            } else {
                value.is_empty()
                    || objects
                        .get(dict, "/AP")
                        .get("/N")
                        .is_some_and(|n| objects.is_stream(n))
            };
            if !fine {
                return Err(wrong());
            }
        }
    }
    Ok(())
}

pub(crate) fn fill(
    job: &mut Job<'_>,
    pdfium: &PdfService,
    (input, facts, given): (&str, &Facts, Option<&str>),
    (values, flatten): (&BTreeMap<String, Vec<String>>, bool),
    out: &Path,
    notices: &mut Vec<String>,
) -> SpResult<Expected> {
    let password = facts.opening_password(given);
    // PDFium trabaja sobre una copia: si hay cifrado, sin él (se borra en cuanto se usa).
    let plain = if facts.encrypted {
        let plain = job.work.path().join("abierto.pdf");
        let mut args: Vec<String> = password_arg(password).into_iter().collect();
        args.extend(["--decrypt", input, path_text(&plain)?].map(str::to_owned));
        job.qpdf(&args)?;
        Some(plain)
    } else {
        None
    };
    let source = match &plain {
        Some(plain) => path_text(plain)?,
        None => input,
    };

    let (objects, form) = load(job, source, None)?;
    if form.entries.is_empty() {
        return Err(refuse("El PDF no tiene campos que rellenar."));
    }
    let mut wanted: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut changes = Changes::new(&objects);
    let mut asked = Vec::new();
    for (id, value) in values {
        let entry = form
            .entries
            .iter()
            .find(|e| e.field.id == *id)
            .ok_or_else(|| refuse("El formulario no tiene uno de los campos pedidos."))?;
        let value = normalize(&entry.field, value)?;
        write(&mut changes, entry, &value)?;
        asked.extend(targets(entry, &value));
        wanted.insert(entry.field.id.as_str(), value);
    }

    job.ctx.progress(0.35, "escribiendo");
    let edited = job.work.path().join("editado.pdf");
    let drawn = job.work.path().join("dibujado.pdf");
    let update = objects.update(changes.finish());
    rewrite(job, source, None, update, &[], &edited)?;
    if let Some(plain) = &plain {
        let _ = std::fs::remove_file(plain);
    }
    let ctx = job.ctx;
    pdfium.redraw_form_fields(&edited, &drawn, &|| ctx.check())?;
    let _ = std::fs::remove_file(&edited);
    let drawn_text = path_text(&drawn)?;

    job.ctx.progress(0.55, "comprobando lo escrito");
    let missing = lacking(job, pdfium, drawn_text, &asked, Look::Characters)?;
    if !missing.is_empty() {
        return Err(refuse(format!(
            "Hay caracteres que no se pueden dibujar en {}: cámbialos (por ejemplo, emojis o símbolos poco comunes). No se generó ninguna copia.",
            several(&missing)
        )));
    }
    let cut = lacking(job, pdfium, drawn_text, &asked, Look::Fit)?;
    if !cut.is_empty() {
        if flatten {
            return Err(refuse(format!(
                "El texto no cabe entero en {} y al aplanar se perdería: acórtalo o desactiva el aplanado.",
                several(&cut)
            )));
        }
        notices.push(format!(
            "El texto no se ve entero en {}: el valor está guardado, pero revisa la copia.",
            several(&cut)
        ));
    }
    // Lo no tocado importa si se va a aplanar (el valor desaparece: queda lo dibujado) o si el
    // documento pedía redibujarlo todo.
    if flatten || form.need_appearances {
        let untouched: Vec<&Entry> = form
            .entries
            .iter()
            .filter(|e| !wanted.contains_key(e.field.id.as_str()))
            .collect();
        check_untouched(
            job,
            pdfium,
            drawn_text,
            (&objects, &form),
            &untouched,
            flatten,
            notices,
        )?;
    }

    // Lo dibujado manda: sin `/NeedAppearances` ni XFA, y con la protección del original.
    let (objects, _) = overlay::read(job, drawn_text, None)?;
    let mut changes = Changes::new(&objects);
    changes.remove_from_form(&["/NeedAppearances", "/XFA"])?;
    let options: Vec<String> = if facts.encrypted {
        std::iter::once(format!("--copy-encryption={input}"))
            .chain(password.map(|p| format!("--encryption-file-password={p}")))
            .collect()
    } else {
        Vec::new()
    };
    let filled = job.work.path().join("relleno.pdf");
    let target = if flatten { filled.as_path() } else { out };
    let update = objects.update(changes.finish());
    rewrite(job, drawn_text, None, update, &options, target)?;
    let _ = std::fs::remove_file(&drawn);
    verify(job, path_text(target)?, password, &wanted)?;

    if form.xfa {
        notices.push(XFA.to_owned());
    }
    if form.calculated {
        notices.push(CALCULATED.to_owned());
    }
    let written: String = wanted.values().flatten().flat_map(|t| t.lines()).collect();
    // Árabe y alfabetos de la India.
    if written.chars().any(|c| matches!(c, '\u{600}'..='\u{dff}')) {
        notices.push(COMPLEX.to_owned());
    }
    if winansi::encode(&written).is_err() {
        notices.push(FOREIGN.to_owned());
    }

    if flatten {
        job.ctx.progress(0.75, "aplanando");
        let filled = path_text(&filled)?;
        return crate::flatten::flatten(job, pdfium, filled, facts, given, out, notices);
    }
    Ok(Expected {
        password: password.map(str::to_owned),
        encrypted: facts.encrypted,
        needs_password: !facts.opens_without_password,
        same_as: Some(facts.protection.clone()),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_way_of_writing_a_text() {
        let read = |s: &str| text(&json!(s)).unwrap();

        assert_eq!(read("u:Niño"), "Niño");
        assert_eq!(read("b:4e69f16f20a0208d6f6b8e"), "Niño € “ok”");
        assert_eq!(read("b:feff00410020d83dde00"), "A 😀");
        assert_eq!(DOC_LOW.chars().count(), 8);
        assert_eq!(DOC_HIGH.chars().count(), 33);
    }

    #[test]
    fn finds_the_font_of_an_appearance() {
        assert_eq!(font_of("0 g /Helv 12 Tf"), Some("/Helv"));
        assert_eq!(font_of("12 Tf"), None);
    }
}
