//! Incrustar las fuentes que faltan: las 14 estándar con las de métricas compatibles del equipo
//! (Arial, Times New Roman y Courier New, o Liberation si está instalada) y el resto con la fuente
//! del equipo del mismo nombre, solo si su licencia (`fsType`) permite incrustarla.
//!
//! Solo fuentes TrueType (`.ttf`, contornos `glyf`). Se incrusta un subconjunto: los glifos de los
//! 256 códigos de la codificación (una fuente simple no puede usar más), con una `cmap` (3,1) nueva
//! y la codificación `WinAnsiEncoding` (con `Differences` si el original decía otra cosa).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

use super::encodings::{self, Base};

// --- Lectura de TrueType -----------------------------------------------------------------------

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn i16_at(d: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn usize_at(d: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32_at(d, at)?).ok()
}

/// Una fuente TrueType en memoria.
pub(crate) struct TrueType<'a> {
    data: &'a [u8],
    tables: BTreeMap<[u8; 4], &'a [u8]>,
}

/// `fsType`: licencia restringida (no se puede incrustar) y solo mapas de bits.
const FS_RESTRICTED: u16 = 0x0002;
const FS_NO_SUBSET: u16 = 0x0100;
const FS_BITMAP_ONLY: u16 = 0x0200;

impl<'a> TrueType<'a> {
    /// `None` si no es una fuente TrueType con contornos `glyf` (las OpenType CFF no valen). De
    /// una colección `.ttc`, la primera.
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        Self::parse_index(data, 0)
    }

    /// La fuente `index` de una colección `.ttc` (o la única de un `.ttf`, con `index` 0).
    pub fn parse_index(data: &'a [u8], index: usize) -> Option<Self> {
        let start = if data.get(..4)? == b"ttcf" {
            let count = usize_at(data, 8)?;
            if index >= count {
                return None;
            }
            usize_at(data, 12 + 4 * index)?
        } else if index == 0 {
            0
        } else {
            return None;
        };
        let version = u32_at(data, start)?;
        if version != 0x0001_0000 && version != u32::from_be_bytes(*b"true") {
            return None;
        }
        let count = usize::from(u16_at(data, start + 4)?);
        let mut tables = BTreeMap::new();
        for i in 0..count {
            let at = start + 12 + 16 * i;
            let tag: [u8; 4] = data.get(at..at + 4)?.try_into().ok()?;
            let offset = usize_at(data, at + 8)?;
            let len = usize_at(data, at + 12)?;
            tables.insert(tag, data.get(offset..offset.checked_add(len)?)?);
        }
        let font = Self { data, tables };
        for tag in [
            b"head", b"hhea", b"maxp", b"hmtx", b"loca", b"glyf", b"cmap",
        ] {
            font.table(tag)?;
        }
        Some(font)
    }

    /// Es parte de una colección: no se puede incrustar entera.
    pub fn in_collection(&self) -> bool {
        self.data.get(..4) == Some(b"ttcf")
    }

    fn table(&self, tag: &[u8; 4]) -> Option<&'a [u8]> {
        self.tables.get(tag).copied()
    }

    pub fn units_per_em(&self) -> u16 {
        self.table(b"head")
            .and_then(|h| u16_at(h, 18))
            .filter(|&u| u > 0)
            .unwrap_or(1000)
    }

    pub fn num_glyphs(&self) -> u16 {
        self.table(b"maxp").and_then(|m| u16_at(m, 4)).unwrap_or(0)
    }

    pub fn fs_type(&self) -> u16 {
        self.table(b"OS/2").and_then(|t| u16_at(t, 8)).unwrap_or(0)
    }

    /// Se puede incrustar: ni licencia restringida ni solo mapas de bits.
    pub fn embeddable(&self) -> bool {
        let fs = self.fs_type();
        fs & 0x000F != FS_RESTRICTED && fs & FS_BITMAP_ONLY == 0
    }

    /// En unidades de la fuente.
    pub fn advance(&self, glyph: u16) -> u16 {
        let (Some(hhea), Some(hmtx)) = (self.table(b"hhea"), self.table(b"hmtx")) else {
            return 0;
        };
        let metrics = u16_at(hhea, 34).unwrap_or(0);
        if metrics == 0 {
            return 0;
        }
        let index = usize::from(glyph.min(metrics - 1));
        u16_at(hmtx, 4 * index).unwrap_or(0)
    }

    /// En milésimas del cuerpo, como `/Widths`.
    pub fn width(&self, glyph: u16) -> i64 {
        let upem = f64::from(self.units_per_em());
        // Anchos de glifo: caben de sobra.
        #[allow(clippy::cast_possible_truncation)]
        let w = (f64::from(self.advance(glyph)) * 1000.0 / upem).round() as i64;
        w
    }

    /// El glifo de `c` según la `cmap` Unicode de Windows ((3,10) o (3,1)); `None` si no lo tiene.
    pub fn glyph(&self, c: char) -> Option<u16> {
        self.glyph_in(3, 10, u32::from(c))
            .or_else(|| self.glyph_in(3, 1, u32::from(c)))
    }

    /// El glifo de `code` en la subtabla (`platform`, `encoding`) de la `cmap` (formatos 0, 4, 6
    /// y 12). `None` si no está o lleva al glifo 0.
    pub fn glyph_in(&self, platform: u16, encoding: u16, code: u32) -> Option<u16> {
        let cmap = self.table(b"cmap")?;
        let count = usize::from(u16_at(cmap, 2)?);
        for i in 0..count {
            let at = 4 + 8 * i;
            if (u16_at(cmap, at)?, u16_at(cmap, at + 2)?) != (platform, encoding) {
                continue;
            }
            let sub = cmap.get(usize_at(cmap, at + 4)?..)?;
            let glyph = match u16_at(sub, 0)? {
                0 => sub
                    .get(6 + usize::try_from(code).ok().filter(|&c| c < 256)?)
                    .map(|&g| u16::from(g)),
                4 => lookup_format4(sub, u16::try_from(code).ok()?),
                6 => {
                    let first = u32::from(u16_at(sub, 6)?);
                    let n = u32::from(u16_at(sub, 8)?);
                    let i = code.checked_sub(first).filter(|&i| i < n)?;
                    u16_at(sub, 10 + 2 * usize::try_from(i).ok()?)
                }
                12 => lookup_format12(sub, code),
                _ => None,
            };
            return glyph.filter(|&g| g != 0);
        }
        None
    }

    /// Las subtablas de la `cmap`: (plataforma, codificación).
    pub fn cmap_encodings(&self) -> Vec<(u16, u16)> {
        let Some(cmap) = self.table(b"cmap") else {
            return Vec::new();
        };
        let count = usize::from(u16_at(cmap, 2).unwrap_or(0));
        (0..count)
            .filter_map(|i| Some((u16_at(cmap, 4 + 8 * i)?, u16_at(cmap, 6 + 8 * i)?)))
            .collect()
    }

    /// Tiene una `cmap` Unicode de Windows.
    pub fn has_unicode_cmap(&self) -> bool {
        let e = self.cmap_encodings();
        e.contains(&(3, 1)) || e.contains(&(3, 10))
    }

    fn glyph_data(&self, glyph: u16) -> Option<&'a [u8]> {
        let head = self.table(b"head")?;
        let loca = self.table(b"loca")?;
        let glyf = self.table(b"glyf")?;
        let g = usize::from(glyph);
        let (start, end) = if i16_at(head, 50)? == 0 {
            (
                2 * usize::from(u16_at(loca, 2 * g)?),
                2 * usize::from(u16_at(loca, 2 * g + 2)?),
            )
        } else {
            (usize_at(loca, 4 * g)?, usize_at(loca, 4 * g + 4)?)
        };
        glyf.get(start..end)
    }

    /// Los glifos que usa el glifo compuesto `glyph`.
    fn components(&self, glyph: u16) -> Vec<u16> {
        let mut found = Vec::new();
        let Some(data) = self.glyph_data(glyph) else {
            return found;
        };
        if data.len() < 10 || i16_at(data, 0).is_none_or(|c| c >= 0) {
            return found;
        }
        let mut at = 10;
        while let (Some(flags), Some(index)) = (u16_at(data, at), u16_at(data, at + 2)) {
            found.push(index);
            at += 4 + if flags & 0x0001 != 0 { 4 } else { 2 };
            at += match () {
                () if flags & 0x0008 != 0 => 2,
                () if flags & 0x0040 != 0 => 4,
                () if flags & 0x0080 != 0 => 8,
                () => 0,
            };
            if flags & 0x0020 == 0 {
                break;
            }
        }
        found
    }

    /// Nombres de la tabla `name` (familia, estilo, completo, PostScript, tipográficos).
    pub fn names(&self) -> Vec<(u16, String)> {
        self.table(b"name").map(read_names).unwrap_or_default()
    }

    pub fn postscript_name(&self) -> Option<String> {
        self.names()
            .into_iter()
            .find(|(id, n)| *id == 6 && !n.is_empty())
            .map(|(_, n)| n)
    }
}

fn lookup_format4(sub: &[u8], code: u16) -> Option<u16> {
    let segments = usize::from(u16_at(sub, 6)? / 2);
    let ends = 14;
    let starts = ends + 2 * segments + 2;
    let deltas = starts + 2 * segments;
    let ranges = deltas + 2 * segments;
    for s in 0..segments {
        let end = u16_at(sub, ends + 2 * s)?;
        if code > end {
            continue;
        }
        let start = u16_at(sub, starts + 2 * s)?;
        if code < start {
            return None;
        }
        let delta = u16_at(sub, deltas + 2 * s)?;
        let range = usize::from(u16_at(sub, ranges + 2 * s)?);
        if range == 0 {
            return Some(code.wrapping_add(delta));
        }
        let at = ranges + 2 * s + range + 2 * usize::from(code - start);
        let glyph = u16_at(sub, at)?;
        return (glyph != 0).then(|| glyph.wrapping_add(delta));
    }
    None
}

fn lookup_format12(sub: &[u8], code: u32) -> Option<u16> {
    let groups = usize_at(sub, 12)?;
    for g in 0..groups {
        let at = 16 + 12 * g;
        let (start, end, first) = (u32_at(sub, at)?, u32_at(sub, at + 4)?, u32_at(sub, at + 8)?);
        if (start..=end).contains(&code) {
            return u16::try_from(first.checked_add(code - start)?).ok();
        }
    }
    None
}

fn read_names(name: &[u8]) -> Vec<(u16, String)> {
    let mut names = Vec::new();
    let (Some(count), Some(storage)) = (u16_at(name, 2), u16_at(name, 4)) else {
        return names;
    };
    for i in 0..usize::from(count) {
        let at = 6 + 12 * i;
        let (Some(platform), Some(encoding), Some(id), Some(len), Some(offset)) = (
            u16_at(name, at),
            u16_at(name, at + 2),
            u16_at(name, at + 6),
            u16_at(name, at + 8),
            u16_at(name, at + 10),
        ) else {
            break;
        };
        if !matches!(id, 1 | 2 | 4 | 6 | 16 | 17) {
            continue;
        }
        let start = usize::from(storage) + usize::from(offset);
        let Some(bytes) = name.get(start..start + usize::from(len)) else {
            continue;
        };
        let text = match (platform, encoding) {
            (3, 0 | 1) | (0, _) => String::from_utf16(
                &bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect::<Vec<_>>(),
            )
            .ok(),
            (1, 0) => Some(bytes.iter().map(|&b| char::from(b)).collect()),
            _ => None,
        };
        if let Some(text) = text {
            names.push((id, text));
        }
    }
    names
}

// --- Fuentes del equipo ------------------------------------------------------------------------

/// Solo letras y cifras ASCII, en minúscula: «Arial,Bold», «Arial-Bold» y «Arial Bold» son lo mismo.
fn key(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Las claves por las que se puede pedir una fuente: su nombre PostScript, el completo y familia
/// más estilo (y la familia sola si es la normal).
fn keys(names: &[(u16, String)]) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    let get = |id: u16| names.iter().filter(move |(i, _)| *i == id).map(|(_, n)| n);
    for n in get(4).chain(get(6)) {
        keys.insert(key(n));
    }
    for (family, style) in [(1, 2), (16, 17)] {
        for f in get(family) {
            for s in get(style) {
                keys.insert(key(&format!("{f}{s}")));
                if matches!(key(s).as_str(), "regular" | "normal" | "roman" | "book") {
                    keys.insert(key(f));
                }
            }
        }
    }
    keys.remove("");
    keys
}

/// Las 14 estándar que se pueden sustituir, con las fuentes de métricas compatibles (por clave).
/// Symbol y ZapfDingbats no: ninguna fuente de Windows tiene sus glifos con sus códigos.
fn substitutes(base: &str) -> Option<&'static [&'static str]> {
    Some(match key(base).as_str() {
        "helvetica" | "arial" | "arialmt" => &["arialmt", "liberationsans"],
        "helveticabold" | "arialbold" | "arialboldmt" => &["arialboldmt", "liberationsansbold"],
        "helveticaoblique" | "helveticaitalic" | "arialitalic" | "arialitalicmt" => {
            &["arialitalicmt", "liberationsansitalic"]
        }
        "helveticaboldoblique"
        | "helveticabolditalic"
        | "arialbolditalic"
        | "arialbolditalicmt" => &["arialbolditalicmt", "liberationsansbolditalic"],
        "timesroman" | "times" | "timesnewroman" | "timesnewromanpsmt" => {
            &["timesnewromanpsmt", "liberationserif"]
        }
        "timesbold" | "timesnewromanbold" | "timesnewromanpsboldmt" => {
            &["timesnewromanpsboldmt", "liberationserifbold"]
        }
        "timesitalic" | "timesnewromanitalic" | "timesnewromanpsitalicmt" => {
            &["timesnewromanpsitalicmt", "liberationserifitalic"]
        }
        "timesbolditalic" | "timesnewromanbolditalic" | "timesnewromanpsbolditalicmt" => {
            &["timesnewromanpsbolditalicmt", "liberationserifbolditalic"]
        }
        "courier" | "couriernew" | "couriernewpsmt" => &["couriernewpsmt", "liberationmono"],
        "courierbold" | "couriernewbold" | "couriernewpsboldmt" => {
            &["couriernewpsboldmt", "liberationmonobold"]
        }
        "courieroblique" | "courieritalic" | "couriernewitalic" | "couriernewpsitalicmt" => {
            &["couriernewpsitalicmt", "liberationmonoitalic"]
        }
        "courierboldoblique"
        | "courierbolditalic"
        | "couriernewbolditalic"
        | "couriernewpsbolditalicmt" => &["couriernewpsbolditalicmt", "liberationmonobolditalic"],
        _ => return None,
    })
}

/// Las fuentes TrueType de las carpetas de fuentes del equipo, por clave de nombre. Las carpetas
/// se leen la primera vez que se pide una fuente (casi ningún documento lo necesita).
pub(crate) struct Library {
    dirs: Vec<PathBuf>,
    by_key: std::sync::OnceLock<BTreeMap<String, (PathBuf, usize)>>,
}

impl Library {
    /// Las carpetas de fuentes del equipo. Windows: la del sistema y la del usuario. macOS: las
    /// del sistema (`/System/Library/Fonts` y `Supplemental`), la compartida y la del usuario.
    pub fn system() -> Self {
        let mut dirs = Vec::new();
        #[cfg(windows)]
        {
            if let Some(windows) = std::env::var_os("WINDIR") {
                dirs.push(PathBuf::from(windows).join("Fonts"));
            }
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                dirs.push(PathBuf::from(local).join("Microsoft/Windows/Fonts"));
            }
        }
        #[cfg(target_os = "macos")]
        {
            dirs.extend(
                [
                    "/System/Library/Fonts",
                    "/System/Library/Fonts/Supplemental",
                    "/Library/Fonts",
                ]
                .map(PathBuf::from),
            );
            if let Some(home) = std::env::var_os("HOME") {
                dirs.push(PathBuf::from(home).join("Library/Fonts"));
            }
        }
        Self::scan(&dirs)
    }

    pub fn scan(dirs: &[PathBuf]) -> Self {
        Self {
            dirs: dirs.to_vec(),
            by_key: std::sync::OnceLock::new(),
        }
    }

    fn index(&self) -> &BTreeMap<String, (PathBuf, usize)> {
        self.by_key.get_or_init(|| {
            let mut by_key = BTreeMap::new();
            for dir in &self.dirs {
                let Ok(entries) = std::fs::read_dir(dir) else {
                    continue;
                };
                let mut files: Vec<PathBuf> = entries
                    .filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| {
                        p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                            e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("ttc")
                        })
                    })
                    .collect();
                files.sort();
                for path in files {
                    for (index, names) in names_of_file(&path).into_iter().enumerate() {
                        let Some(names) = names else { continue };
                        for k in keys(&names) {
                            by_key.entry(k).or_insert_with(|| (path.clone(), index));
                        }
                    }
                }
            }
            by_key
        })
    }

    /// La fuente del equipo para `base` (sin la etiqueta de subconjunto): la del mismo nombre o,
    /// si es una de las 14 estándar, una de métricas compatibles. Devuelve el archivo, la fuente
    /// dentro de él (en un `.ttc`) y si es otra fuente.
    pub fn find(&self, base: &str) -> Option<(PathBuf, usize, bool)> {
        let index = self.index();
        // En macOS las 14 estándar existen con su propio nombre (`Helvetica.ttc`, `Times.ttc`,
        // `Courier.ttc`) pero como colecciones con otras tablas: no se pueden incrustar. Se
        // prefieren las de métricas compatibles (Arial, Times New Roman, Courier New).
        #[cfg(target_os = "macos")]
        if let Some(hit) = substitutes(base).and_then(|ks| {
            ks.iter()
                .find_map(|k| index.get(*k).map(|(p, i)| (p.clone(), *i, *k != key(base))))
        }) {
            return Some(hit);
        }
        if let Some((path, i)) = index.get(&key(base)) {
            return Some((path.clone(), *i, false));
        }
        substitutes(base)?
            .iter()
            .find_map(|k| index.get(*k))
            .map(|(p, i)| (p.clone(), *i, true))
    }
}

/// Los nombres de cada fuente de un archivo (`None` en las que no son TrueType con `glyf`),
/// leyendo solo las cabeceras y la tabla `name`.
fn names_of_file(path: &Path) -> Vec<Option<Vec<(u16, String)>>> {
    let Ok(mut file) = File::open(path) else {
        return Vec::new();
    };
    let mut head = [0u8; 12];
    if file.read_exact(&mut head).is_err() {
        return Vec::new();
    }
    let starts: Vec<u64> = if &head[..4] == b"ttcf" {
        let count = u32_at(&head, 8).unwrap_or(0).min(64);
        let mut offsets = vec![0u8; 4 * usize::try_from(count).unwrap_or(0)];
        if file.read_exact(&mut offsets).is_err() {
            return Vec::new();
        }
        offsets
            .as_chunks::<4>()
            .0
            .iter()
            .map(|o| u64::from(u32::from_be_bytes(*o)))
            .collect()
    } else {
        vec![0]
    };
    starts
        .into_iter()
        .map(|start| names_at(&mut file, start))
        .collect()
}

fn names_at(file: &mut File, start: u64) -> Option<Vec<(u16, String)>> {
    let mut head = [0u8; 12];
    file.seek(SeekFrom::Start(start)).ok()?;
    file.read_exact(&mut head).ok()?;
    let version = u32_at(&head, 0)?;
    if version != 0x0001_0000 && version != u32::from_be_bytes(*b"true") {
        return None;
    }
    let count = usize::from(u16_at(&head, 4)?);
    let mut records = vec![0u8; 16 * count];
    file.read_exact(&mut records).ok()?;
    let mut name = None;
    let mut has_glyf = false;
    for r in records.as_chunks::<16>().0 {
        match &r[..4] {
            b"name" => name = Some((u32_at(r, 8)?, u32_at(r, 12)?)),
            b"glyf" => has_glyf = true,
            _ => {}
        }
    }
    let (offset, len) = name?;
    if !has_glyf || len > 1 << 20 {
        return None;
    }
    file.seek(SeekFrom::Start(u64::from(offset))).ok()?;
    let mut table = vec![0u8; usize::try_from(len).ok()?];
    file.read_exact(&mut table).ok()?;
    Some(read_names(&table))
}

// --- Incrustar ---------------------------------------------------------------------------------

/// Por qué no se puede incrustar una fuente. Cada caso se dice al usuario con el nombre.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    NotFound,
    Restricted,
    Unsupported,
    Missing(Vec<char>),
    Metrics,
}

impl Refusal {
    pub fn message(&self, font: &str) -> String {
        match self {
            Self::NotFound => format!(
                "La fuente «{font}» no está incrustada en el PDF ni instalada en este equipo: no se puede convertir a PDF/A."
            ),
            Self::Restricted => format!(
                "La licencia de la fuente «{font}» no permite incrustarla: no se puede convertir a PDF/A."
            ),
            Self::Unsupported => format!(
                "La fuente «{font}» no está incrustada y no se puede incrustar (tipo o codificación no admitidos): no se puede convertir a PDF/A."
            ),
            Self::Missing(chars) => {
                let list: String = chars
                    .iter()
                    .take(10)
                    .collect::<Vec<_>>()
                    .iter()
                    .map(|c| format!("«{c}» "))
                    .collect();
                format!(
                    "La fuente del equipo para «{font}» no tiene todos los caracteres del documento ({}): no se puede convertir a PDF/A.",
                    list.trim_end()
                )
            }
            Self::Metrics => format!(
                "La fuente «{font}» del equipo no tiene las mismas medidas que la del documento: no se puede convertir a PDF/A sin cambiar su aspecto."
            ),
        }
    }
}

/// Lo que se hizo al incrustar.
pub(crate) struct Embedded {
    /// Con qué fuente, si no es la del mismo nombre.
    pub substitute: Option<String>,
}

/// El carácter de cada código de la fuente simple `font` según su `/Encoding`. `None` si la
/// codificación no se entiende.
fn code_chars(doc: &Document, font: &Dictionary) -> Option<[Option<char>; 256]> {
    let simple_type1 = matches!(
        font.get(b"Subtype").ok()?.as_name().ok()?,
        b"Type1" | b"MMType1"
    );
    let encoding = font
        .get(b"Encoding")
        .ok()
        .and_then(|e| doc.dereference(e).ok().map(|(_, e)| e));
    let (base, differences) = match encoding {
        None => (Base::Standard, None),
        Some(Object::Name(n)) => (Base::from_name(n)?, None),
        Some(Object::Dictionary(d)) => {
            let base = match d.get(b"BaseEncoding") {
                Ok(b) => Base::from_name(b.as_name().ok()?)?,
                Err(_) => Base::Standard,
            };
            let differences = match d.get(b"Differences") {
                Ok(v) => Some(doc.dereference(v).ok()?.1.as_array().ok()?),
                Err(_) => None,
            };
            (base, differences)
        }
        Some(_) => return None,
    };
    // Sin /Encoding, una TrueType no simbólica también usa StandardEncoding.
    let _ = simple_type1;
    let mut chars = [None; 256];
    for (code, slot) in chars.iter_mut().enumerate() {
        *slot = base.char_of(u8::try_from(code).ok()?);
    }
    if let Some(differences) = differences {
        let mut code: Option<usize> = None;
        for item in differences {
            match item {
                Object::Integer(i) => code = usize::try_from(*i).ok(),
                Object::Name(name) => {
                    let c = code?;
                    let name = std::str::from_utf8(name).ok()?;
                    *chars.get_mut(c)? = if name == ".notdef" {
                        None
                    } else {
                        Some(encodings::char_of(name)?)
                    };
                    code = Some(c + 1);
                }
                _ => return None,
            }
        }
    }
    Some(chars)
}

/// Lo que usa el documento de una fuente simple: códigos y, si los tiene, sus anchos.
fn declared_widths(doc: &Document, font: &Dictionary) -> Option<BTreeMap<u8, f32>> {
    let first = font.get(b"FirstChar").ok()?.as_i64().ok()?;
    let widths = doc
        .dereference(font.get(b"Widths").ok()?)
        .ok()?
        .1
        .as_array()
        .ok()?;
    let mut found = BTreeMap::new();
    for (i, w) in widths.iter().enumerate() {
        let code = u8::try_from(first + i64::try_from(i).ok()?).ok()?;
        let w = doc.dereference(w).ok()?.1.as_float().ok()?;
        found.insert(code, w);
    }
    Some(found)
}

/// Una etiqueta de subconjunto (`ABCDEF+`) que depende de la fuente y de los glifos.
fn subset_tag(name: &str, glyphs: &BTreeSet<u16>) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name
        .bytes()
        .chain(glyphs.iter().flat_map(|g| g.to_be_bytes()))
    {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (0..6)
        .map(|i| char::from(b'A' + u8::try_from((hash >> (i * 5)) % 26).unwrap_or(0)))
        .collect()
}

/// Incrusta en el sitio la fuente simple `id` (sin programa de fuente). `used` son los códigos
/// que muestra el documento con ella.
pub(crate) fn embed(
    doc: &mut Document,
    library: &Library,
    id: ObjectId,
    used: &BTreeSet<u8>,
) -> Result<Embedded, Refusal> {
    let font = doc
        .get_dictionary(id)
        .map_err(|_| Refusal::Unsupported)?
        .clone();
    let base = font
        .get(b"BaseFont")
        .and_then(Object::as_name)
        .map(|n| String::from_utf8_lossy(n).into_owned())
        .unwrap_or_default();
    let plain = base.split_once('+').map_or(base.as_str(), |(_, n)| n);
    let subtype = font
        .get(b"Subtype")
        .and_then(Object::as_name)
        .unwrap_or(b"");
    if !matches!(subtype, b"Type1" | b"MMType1" | b"TrueType") {
        return Err(Refusal::Unsupported);
    }
    if matches!(key(plain).as_str(), "symbol" | "zapfdingbats") {
        return Err(Refusal::NotFound);
    }
    if plain.is_empty() {
        return Err(Refusal::Unsupported);
    }
    // Simbólica: sus códigos no dicen qué carácter es cada uno.
    let flags = font
        .get(b"FontDescriptor")
        .ok()
        .and_then(|d| doc.dereference(d).ok())
        .and_then(|(_, d)| d.as_dict().ok())
        .and_then(|d| d.get(b"Flags").ok())
        .and_then(|f| f.as_i64().ok())
        .unwrap_or(32);
    if flags & 4 != 0 && flags & 32 == 0 {
        return Err(Refusal::Unsupported);
    }
    let chars = code_chars(doc, &font).ok_or(Refusal::Unsupported)?;
    let (path, index, substituted) = library.find(plain).ok_or(Refusal::NotFound)?;
    let data = std::fs::read(&path).map_err(|_| Refusal::NotFound)?;
    let tt = TrueType::parse_index(&data, index).ok_or(Refusal::Unsupported)?;
    if !tt.embeddable() {
        return Err(Refusal::Restricted);
    }
    if !tt.has_unicode_cmap() {
        return Err(Refusal::Unsupported);
    }

    // Código → glifo.
    let mut glyph_of = [None::<u16>; 256];
    for (code, c) in chars.iter().enumerate() {
        glyph_of[code] = c.and_then(|c| tt.glyph(c));
    }
    let missing: Vec<char> = used
        .iter()
        .filter(|&&code| glyph_of[usize::from(code)].is_none())
        .filter_map(|&code| chars[usize::from(code)])
        .collect();
    if !missing.is_empty() {
        return Err(Refusal::Missing(missing));
    }
    if used.iter().any(|&code| chars[usize::from(code)].is_none()) {
        // El original mostraba el glifo vacío (.notdef): PDF/A no lo admite.
        return Err(Refusal::Unsupported);
    }
    // Con anchos propios, los de la fuente tienen que ser casi los mismos (2 milésimas).
    if let Some(declared) = declared_widths(doc, &font) {
        for &code in used {
            let (Some(&w), Some(g)) = (declared.get(&code), glyph_of[usize::from(code)]) else {
                continue;
            };
            #[allow(clippy::cast_precision_loss)]
            if (w - tt.width(g) as f32).abs() > 2.0 {
                return Err(Refusal::Metrics);
            }
        }
    }

    let mut keep: BTreeSet<u16> = glyph_of.iter().flatten().copied().collect();
    keep.insert(0);
    let program = if tt.fs_type() & FS_NO_SUBSET != 0 {
        // Entera; de una colección no se puede.
        if tt.in_collection() {
            return Err(Refusal::Unsupported);
        }
        data.clone()
    } else {
        subset(&tt, &mut keep, &chars, &glyph_of).ok_or(Refusal::Unsupported)?
    };

    let codes: Vec<usize> = (0..256).filter(|&c| glyph_of[c].is_some()).collect();
    let (Some(&first), Some(&last)) = (codes.first(), codes.last()) else {
        return Err(Refusal::Unsupported);
    };
    let widths: Vec<Object> = (first..=last)
        .map(|c| glyph_of[c].map_or(0, |g| tt.width(g)).into())
        .collect();

    // WinAnsi y, donde el original decía otra cosa, `Differences`.
    let mut differences: Vec<Object> = Vec::new();
    let mut last_code: Option<usize> = None;
    for (code, c) in chars.iter().enumerate() {
        let Some(c) = *c else { continue };
        let byte = u8::try_from(code).unwrap_or(0);
        if Base::WinAnsi.char_of(byte) == Some(c) {
            continue;
        }
        let name = encodings::name_of(c).ok_or(Refusal::Unsupported)?;
        if last_code.is_none_or(|l| l + 1 != code) {
            differences.push(i64::try_from(code).unwrap_or(0).into());
        }
        differences.push(Object::Name(name.into_bytes()));
        last_code = Some(code);
    }
    let encoding: Object = if differences.is_empty() {
        "WinAnsiEncoding".into()
    } else {
        dictionary! {
            "Type" => "Encoding",
            "BaseEncoding" => "WinAnsiEncoding",
            "Differences" => differences,
        }
        .into()
    };

    let ps = tt
        .postscript_name()
        .map_or_else(|| key(plain), |n| key_ps(&n));
    let name = format!("{}+{ps}", subset_tag(&ps, &keep));
    let length = i64::try_from(program.len()).unwrap_or(0);
    let file = doc.add_object(Stream::new(dictionary! { "Length1" => length }, program));
    let descriptor = doc.add_object(descriptor(&tt, &name, file));

    let mut new = font;
    for key in [
        "FontDescriptor",
        "Widths",
        "FirstChar",
        "LastChar",
        "Encoding",
    ] {
        new.remove(key.as_bytes());
    }
    new.set("Subtype", "TrueType");
    new.set("BaseFont", Object::Name(name.into_bytes()));
    new.set("FirstChar", i64::try_from(first).unwrap_or(0));
    new.set("LastChar", i64::try_from(last).unwrap_or(0));
    new.set("Widths", widths);
    new.set("Encoding", encoding);
    new.set("FontDescriptor", descriptor);
    doc.objects.insert(id, new.into());

    Ok(Embedded {
        substitute: substituted.then(|| {
            tt.names()
                .into_iter()
                .find(|(i, _)| *i == 4)
                .map_or(ps, |(_, n)| n)
        }),
    })
}

/// Un nombre PostScript válido como nombre PDF (sin espacios ni delimitadores).
fn key_ps(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_graphic() && !"()<>[]{}/%#".contains(*c))
        .collect()
}

fn descriptor(tt: &TrueType<'_>, name: &str, file: ObjectId) -> Dictionary {
    let upem = f64::from(tt.units_per_em());
    #[allow(clippy::cast_possible_truncation)]
    let scale = |v: i16| (f64::from(v) * 1000.0 / upem).round() as i64;
    let head = tt.table(b"head").unwrap_or_default();
    let bbox: Vec<Object> = [36, 38, 40, 42]
        .iter()
        .map(|&at| scale(i16_at(head, at).unwrap_or(0)).into())
        .collect();
    let hhea = tt.table(b"hhea").unwrap_or_default();
    let os2 = tt.table(b"OS/2").unwrap_or_default();
    let ascent = scale(i16_at(hhea, 4).unwrap_or(800));
    let descent = scale(i16_at(hhea, 6).unwrap_or(-200));
    let cap = match u16_at(os2, 0) {
        Some(v) if v >= 2 => i16_at(os2, 88).map_or(ascent, scale),
        _ => ascent,
    };
    let weight = i64::from(u16_at(os2, 4).unwrap_or(400));
    let post = tt.table(b"post").unwrap_or_default();
    let italic = f64::from(u32_at(post, 4).map_or(0, |v| v.cast_signed())) / 65536.0;
    let fixed = u32_at(post, 12).unwrap_or(0) != 0;
    let mut flags = 32; // no simbólica
    if fixed {
        flags |= 1;
    }
    if italic != 0.0 {
        flags |= 64;
    }
    #[allow(clippy::cast_possible_truncation)]
    let italic = (italic * 10.0).round() as i64;
    dictionary! {
        "Type" => "FontDescriptor",
        "FontName" => Object::Name(name.as_bytes().to_vec()),
        "Flags" => flags,
        "FontBBox" => bbox,
        "ItalicAngle" => Object::Real(f32::from(i16::try_from(italic).unwrap_or(0)) / 10.0),
        "Ascent" => ascent,
        "Descent" => descent,
        "CapHeight" => cap,
        "StemV" => 10 + 220 * (weight - 50).max(0) / 900,
        "FontFile2" => file,
    }
}

// --- Subconjunto -------------------------------------------------------------------------------

/// La fuente con los contornos solo de `keep` (y los glifos que estos usan, que se añaden), una
/// `cmap` (3,1) solo con los caracteres de `chars` y `post` sin nombres. Mismos números de glifo
/// y mismas métricas: los anchos no cambian.
fn subset(
    tt: &TrueType<'_>,
    keep: &mut BTreeSet<u16>,
    chars: &[Option<char>; 256],
    glyph_of: &[Option<u16>; 256],
) -> Option<Vec<u8>> {
    let glyphs = tt.num_glyphs();
    let mut pending: Vec<u16> = keep.iter().copied().collect();
    while let Some(g) = pending.pop() {
        for c in tt.components(g) {
            if c < glyphs && keep.insert(c) {
                pending.push(c);
            }
        }
    }

    let mut glyf = Vec::new();
    let mut loca = Vec::with_capacity(4 * (usize::from(glyphs) + 1));
    for g in 0..glyphs {
        loca.extend(u32::try_from(glyf.len()).ok()?.to_be_bytes());
        if keep.contains(&g) {
            glyf.extend(tt.glyph_data(g)?);
            while glyf.len() % 4 != 0 {
                glyf.push(0);
            }
        }
    }
    loca.extend(u32::try_from(glyf.len()).ok()?.to_be_bytes());

    let mut head = tt.table(b"head")?.to_vec();
    head.get_mut(8..12)?.copy_from_slice(&[0; 4]);
    head.get_mut(50..52)?.copy_from_slice(&1i16.to_be_bytes());

    let mut pairs: BTreeMap<u16, u16> = BTreeMap::new();
    for (c, g) in chars.iter().zip(glyph_of) {
        if let (Some(c), Some(g)) = (c, g)
            && let Ok(u) = u16::try_from(u32::from(*c))
        {
            pairs.insert(u, *g);
        }
    }
    let cmap = cmap_format4(&pairs);

    let mut post = tt.table(b"post")?.get(..32)?.to_vec();
    post.get_mut(0..4)?
        .copy_from_slice(&0x0003_0000u32.to_be_bytes());

    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    tables.insert(*b"head", head);
    tables.insert(*b"loca", loca);
    tables.insert(*b"glyf", glyf);
    tables.insert(*b"cmap", cmap);
    tables.insert(*b"post", post);
    for tag in [
        b"hhea", b"hmtx", b"maxp", b"OS/2", b"name", b"cvt ", b"fpgm", b"prep", b"gasp",
    ] {
        if let Some(t) = tt.table(tag) {
            tables.insert(*tag, t.to_vec());
        }
    }
    let _ = tt.data;
    Some(write_sfnt(&tables))
}

/// Una `cmap` con una sola subtabla (3,1) de formato 4: un segmento por carácter.
fn cmap_format4(pairs: &BTreeMap<u16, u16>) -> Vec<u8> {
    let mut segments: Vec<(u16, u16)> = pairs
        .iter()
        .filter(|(u, _)| **u != 0xFFFF)
        .map(|(&u, &g)| (u, g))
        .collect();
    // El segmento final obligatorio.
    segments.push((0xFFFF, 0));
    let n = u16::try_from(segments.len()).unwrap_or(0);
    let mut sub = Vec::new();
    let length = 16 + 8 * usize::from(n);
    sub.extend(4u16.to_be_bytes());
    sub.extend(u16::try_from(length).unwrap_or(0).to_be_bytes());
    sub.extend(0u16.to_be_bytes()); // idioma
    sub.extend((2 * n).to_be_bytes());
    let mut power = 1u16;
    let mut log = 0u16;
    while power * 2 <= n {
        power *= 2;
        log += 1;
    }
    sub.extend((2 * power).to_be_bytes());
    sub.extend(log.to_be_bytes());
    sub.extend((2 * n - 2 * power).to_be_bytes());
    for (u, _) in &segments {
        sub.extend(u.to_be_bytes());
    }
    sub.extend(0u16.to_be_bytes());
    for (u, _) in &segments {
        sub.extend(u.to_be_bytes());
    }
    for (u, g) in &segments {
        let delta = if *u == 0xFFFF { 1 } else { g.wrapping_sub(*u) };
        sub.extend(delta.to_be_bytes());
    }
    for _ in &segments {
        sub.extend(0u16.to_be_bytes());
    }
    let mut cmap = Vec::new();
    cmap.extend(0u16.to_be_bytes());
    cmap.extend(1u16.to_be_bytes());
    cmap.extend(3u16.to_be_bytes());
    cmap.extend(1u16.to_be_bytes());
    cmap.extend(12u32.to_be_bytes());
    cmap.extend(sub);
    cmap
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, c| {
        let mut word = [0u8; 4];
        word[..c.len()].copy_from_slice(c);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

fn write_sfnt(tables: &BTreeMap<[u8; 4], Vec<u8>>) -> Vec<u8> {
    let n = u16::try_from(tables.len()).unwrap_or(0);
    let mut power = 1u16;
    let mut log = 0u16;
    while power * 2 <= n {
        power *= 2;
        log += 1;
    }
    let mut out = Vec::new();
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend(n.to_be_bytes());
    out.extend((power * 16).to_be_bytes());
    out.extend(log.to_be_bytes());
    out.extend((n * 16 - power * 16).to_be_bytes());
    let mut offset = 12 + 16 * tables.len();
    let mut body = Vec::new();
    let mut head_at = None;
    for (tag, data) in tables {
        out.extend(tag);
        out.extend(checksum(data).to_be_bytes());
        out.extend(u32::try_from(offset).unwrap_or(0).to_be_bytes());
        out.extend(u32::try_from(data.len()).unwrap_or(0).to_be_bytes());
        if tag == b"head" {
            head_at = Some(offset);
        }
        body.extend(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        offset = 12 + 16 * tables.len() + body.len();
    }
    out.extend(body);
    if let Some(at) = head_at {
        let adjust = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        if let Some(slot) = out.get_mut(at + 8..at + 12) {
            slot.copy_from_slice(&adjust.to_be_bytes());
        }
    }
    out
}

fn descriptor_flags(doc: &Document, font: &Dictionary) -> i64 {
    font.get(b"FontDescriptor")
        .ok()
        .and_then(|d| doc.dereference(d).ok())
        .and_then(|(_, d)| d.as_dict().ok())
        .and_then(|d| d.get(b"Flags").ok())
        .and_then(|f| f.as_i64().ok())
        .unwrap_or(0)
}

/// Comprueba una TrueType simple incrustada como lo pide PDF/A-2 (6.2.11.2 a 6.2.11.8): anchos
/// declarados completos, reglas de codificación y `cmap` de las simbólicas y no simbólicas y,
/// para cada código usado, glifo presente (no `.notdef`) con el ancho del programa (±1). Lo que
/// no se puede comprobar aquí también es un error: no se da por bueno.
pub(crate) fn verify_simple(
    doc: &Document,
    font: &Dictionary,
    program: &[u8],
    used: &BTreeSet<u16>,
) -> Result<(), String> {
    let tt = TrueType::parse(program).ok_or("programa de fuente ilegible")?;
    let first = font
        .get(b"FirstChar")
        .and_then(Object::as_i64)
        .map_err(|_| "sin FirstChar")?;
    let last = font
        .get(b"LastChar")
        .and_then(Object::as_i64)
        .map_err(|_| "sin LastChar")?;
    let widths = font
        .get(b"Widths")
        .ok()
        .and_then(|w| doc.dereference(w).ok())
        .and_then(|(_, w)| w.as_array().ok())
        .ok_or("sin Widths")?;
    if i64::try_from(widths.len()).ok() != Some(last - first + 1) {
        return Err("Widths no cuadra con FirstChar y LastChar".to_owned());
    }
    let symbolic = descriptor_flags(doc, font) & 4 != 0;
    let encodings = tt.cmap_encodings();
    let chars = if symbolic {
        if font.has(b"Encoding") {
            return Err("simbólica con /Encoding".to_owned());
        }
        if encodings.len() != 1 && !encodings.contains(&(3, 0)) {
            return Err("simbólica sin cmap (3,0)".to_owned());
        }
        None
    } else {
        if encodings.iter().all(|e| *e == (3, 0)) {
            return Err("no simbólica sin cmap no simbólica".to_owned());
        }
        let encoding = font
            .get(b"Encoding")
            .ok()
            .and_then(|e| doc.dereference(e).ok())
            .map(|(_, e)| e);
        let base_ok = |n: &[u8]| matches!(n, b"WinAnsiEncoding" | b"MacRomanEncoding");
        match encoding {
            Some(Object::Name(n)) if base_ok(n) => {}
            Some(Object::Dictionary(d))
                if d.get(b"BaseEncoding")
                    .and_then(Object::as_name)
                    .is_ok_and(base_ok) => {}
            _ => return Err("codificación no admitida".to_owned()),
        }
        if !tt.has_unicode_cmap() {
            return Err("sin cmap Unicode".to_owned());
        }
        Some(code_chars(doc, font).ok_or("Differences con nombres que no son de la AGL")?)
    };
    let glyph_for = |code: u8| -> Option<u16> {
        match &chars {
            Some(chars) => chars[usize::from(code)].and_then(|c| tt.glyph(c)),
            None if encodings.contains(&(3, 0)) => {
                let c = u32::from(code);
                tt.glyph_in(3, 0, c)
                    .or_else(|| tt.glyph_in(3, 0, 0xF000 | c))
                    .or_else(|| tt.glyph_in(3, 0, 0xF100 | c))
                    .or_else(|| tt.glyph_in(3, 0, 0xF200 | c))
            }
            None => {
                let (p, e) = *encodings.first()?;
                tt.glyph_in(p, e, u32::from(code))
            }
        }
    };
    for &code in used {
        let code = u8::try_from(code).map_err(|_| "código de más de un byte")?;
        let w = usize::try_from(i64::from(code) - first)
            .ok()
            .and_then(|i| widths.get(i))
            .and_then(|w| doc.dereference(w).ok())
            .and_then(|(_, w)| w.as_float().ok())
            .ok_or("código fuera de FirstChar y LastChar")?;
        let g = glyph_for(code)
            .filter(|&g| g < tt.num_glyphs())
            .ok_or_else(|| format!("el código {code} no tiene glifo"))?;
        #[allow(clippy::cast_precision_loss)]
        if (w - tt.width(g) as f32).abs() > 1.0 {
            return Err(format!("el ancho del código {code} no es el de la fuente"));
        }
    }
    Ok(())
}

/// Lo mismo para una CIDFontType2 con `Identity-H`/`-V` (el código de dos bytes es el CID).
pub(crate) fn verify_cid(
    doc: &Document,
    cid: &Dictionary,
    program: &[u8],
    used: &BTreeSet<u16>,
) -> Result<(), String> {
    let tt = TrueType::parse(program).ok_or("programa de fuente ilegible")?;
    let map: Option<Vec<u8>> = match cid.get(b"CIDToGIDMap").ok().map(|m| doc.dereference(m)) {
        Some(Ok((_, Object::Name(n)))) if n == b"Identity" => None,
        Some(Ok((_, Object::Stream(s)))) => Some(
            s.decompressed_content_with_limit(1 << 20)
                .map_err(|_| "CIDToGIDMap ilegible")?,
        ),
        _ => return Err("CIDToGIDMap que no se puede leer".to_owned()),
    };
    let default = cid
        .get(b"DW")
        .ok()
        .and_then(|w| doc.dereference(w).ok())
        .and_then(|(_, w)| w.as_float().ok())
        .unwrap_or(1000.0);
    let widths = cid_widths(doc, cid).ok_or("W ilegible")?;
    for &c in used {
        let g = match &map {
            None => c,
            Some(bytes) => {
                let at = 2 * usize::from(c);
                bytes
                    .get(at..at + 2)
                    .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
            }
        };
        if c == 0 || g == 0 || g >= tt.num_glyphs() {
            return Err(format!("el CID {c} no tiene glifo"));
        }
        let w = widths.get(&c).copied().unwrap_or(default);
        #[allow(clippy::cast_precision_loss)]
        if (w - tt.width(g) as f32).abs() > 1.0 {
            return Err(format!("el ancho del CID {c} no es el de la fuente"));
        }
    }
    Ok(())
}

/// Los anchos de `/W`: `c [w1 w2 …]` y `c1 c2 w`.
fn cid_widths(doc: &Document, cid: &Dictionary) -> Option<BTreeMap<u16, f32>> {
    let mut found = BTreeMap::new();
    let Ok(w) = cid.get(b"W") else {
        return Some(found);
    };
    let items = doc.dereference(w).ok()?.1.as_array().ok()?;
    let num = |o: &Object| doc.dereference(o).ok().and_then(|(_, o)| o.as_float().ok());
    let mut i = 0;
    while i < items.len() {
        let first = u16::try_from(doc.dereference(&items[i]).ok()?.1.as_i64().ok()?).ok()?;
        match doc.dereference(items.get(i + 1)?).ok()?.1 {
            Object::Array(list) => {
                for (k, w) in list.iter().enumerate() {
                    let c = first.checked_add(u16::try_from(k).ok()?)?;
                    found.insert(c, num(w)?);
                }
                i += 2;
            }
            other => {
                let last = u16::try_from(other.as_i64().ok()?).ok()?;
                let w = num(items.get(i + 2)?)?;
                for c in first..=last {
                    found.insert(c, w);
                }
                i += 3;
            }
        }
    }
    Some(found)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[cfg(windows)]
    const ARIAL: &str = r"C:\Windows\Fonts\arial.ttf";
    /// Arial viene con macOS 13+ (otra versión que la de Windows: otra suma de comprobación).
    #[cfg(not(windows))]
    const ARIAL: &str = "/System/Library/Fonts/Supplemental/Arial.ttf";

    #[test]
    fn keys_match_pdf_names() {
        assert_eq!(key("Arial,Bold"), "arialbold");
        assert_eq!(key("Times New Roman"), "timesnewroman");
        assert!(substitutes("Helvetica-BoldOblique").is_some());
        assert!(substitutes("ZapfDingbats").is_none());
    }

    #[test]
    fn reads_and_subsets_arial() {
        let Ok(data) = std::fs::read(ARIAL) else {
            eprintln!("SKIP: sin Arial");
            return;
        };
        let tt = TrueType::parse(&data).unwrap();
        assert!(tt.embeddable());
        let a = tt.glyph('A').unwrap();
        assert_eq!(tt.width(a), 667);
        assert_eq!(tt.postscript_name().as_deref(), Some("ArialMT"));
        let names = tt.names();
        assert!(keys(&names).contains("arial"), "{:?}", keys(&names));

        let mut chars = [None; 256];
        let mut glyph_of = [None; 256];
        for code in 0x20..=0xFFu8 {
            chars[usize::from(code)] = Base::WinAnsi.char_of(code);
            glyph_of[usize::from(code)] = chars[usize::from(code)].and_then(|c| tt.glyph(c));
        }
        let mut keep: BTreeSet<u16> = glyph_of.iter().flatten().copied().collect();
        keep.insert(0);
        let small = subset(&tt, &mut keep, &chars, &glyph_of).unwrap();
        assert!(
            small.len() < data.len() / 4,
            "{} de {}",
            small.len(),
            data.len()
        );
        let sub = TrueType::parse(&small).unwrap();
        assert_eq!(sub.num_glyphs(), tt.num_glyphs());
        for c in ['A', 'é', '€', 'ñ', '“'] {
            let g = sub.glyph(c).unwrap();
            assert_eq!(Some(g), tt.glyph(c));
            assert_eq!(sub.width(g), tt.width(g));
            assert!(!sub.glyph_data(g).unwrap().is_empty());
        }
        // La suma fija es la del Arial de Windows; la de macOS es otra versión de la fuente.
        #[cfg(windows)]
        assert_eq!(checksum(&small), 0xB1B0_AFBA);
    }

    /// Las reglas de TrueType incrustadas que se comprueban sin veraPDF.
    #[test]
    fn verifies_embedded_true_type() {
        let Ok(data) = std::fs::read(ARIAL) else {
            eprintln!("SKIP: sin Arial");
            return;
        };
        let doc = Document::with_version("1.7");
        let font = |flags: i64, encoding: Option<Object>, width: i64| {
            let mut f = dictionary! {
                "Subtype" => "TrueType", "FirstChar" => 65, "LastChar" => 65,
                "Widths" => vec![width.into()],
                "FontDescriptor" => dictionary! { "Flags" => flags },
            };
            if let Some(e) = encoding {
                f.set("Encoding", e);
            }
            f
        };
        let used = BTreeSet::from([u16::from(b'A')]);
        let check = |f: &Dictionary| verify_simple(&doc, f, &data, &used);
        assert_eq!(
            check(&font(32, Some("WinAnsiEncoding".into()), 667)),
            Ok(())
        );
        assert!(check(&font(32, Some("WinAnsiEncoding".into()), 700)).is_err());
        assert!(check(&font(32, Some("StandardEncoding".into()), 667)).is_err());
        assert!(check(&font(32, None, 667)).is_err());
        assert!(check(&font(4, Some("WinAnsiEncoding".into()), 667)).is_err());
        assert!(check(&font(4, None, 667)).is_err());
        let mut long = font(32, Some("WinAnsiEncoding".into()), 667);
        long.set("LastChar", 66);
        assert!(check(&long).is_err());

        let cid = |w: i64| {
            dictionary! { "CIDToGIDMap" => "Identity", "W" => vec![36.into(), vec![w.into()].into()] }
        };
        let one = |c: u16| BTreeSet::from([c]);
        assert_eq!(verify_cid(&doc, &cid(667), &data, &one(36)), Ok(()));
        assert!(verify_cid(&doc, &cid(700), &data, &one(36)).is_err());
        assert!(verify_cid(&doc, &cid(667), &data, &one(0)).is_err());
        assert!(verify_cid(&doc, &cid(667), &data, &one(0xFFF0)).is_err());
    }

    #[test]
    fn restricted_licence_is_not_embeddable() {
        let Ok(mut data) = std::fs::read(ARIAL) else {
            eprintln!("SKIP: sin Arial");
            return;
        };
        let os2 = {
            let tt = TrueType::parse(&data).unwrap();
            let table = tt.table(b"OS/2").unwrap();
            table.as_ptr() as usize - data.as_ptr() as usize
        };
        data[os2 + 8..os2 + 10].copy_from_slice(&FS_RESTRICTED.to_be_bytes());
        assert!(!TrueType::parse(&data).unwrap().embeddable());
        data[os2 + 8..os2 + 10].copy_from_slice(&0x0004u16.to_be_bytes());
        assert!(TrueType::parse(&data).unwrap().embeddable());
        data[os2 + 8..os2 + 10].copy_from_slice(&FS_BITMAP_ONLY.to_be_bytes());
        assert!(!TrueType::parse(&data).unwrap().embeddable());
    }

    #[test]
    fn restricted_system_font_is_refused() {
        let Ok(mut data) = std::fs::read(ARIAL) else {
            eprintln!("SKIP: sin Arial");
            return;
        };
        let os2 = {
            let tt = TrueType::parse(&data).unwrap();
            tt.table(b"OS/2").unwrap().as_ptr() as usize - data.as_ptr() as usize
        };
        data[os2 + 8..os2 + 10].copy_from_slice(&FS_RESTRICTED.to_be_bytes());
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("restringida.ttf"), &data).unwrap();
        let library = Library::scan(&[dir.path().to_path_buf()]);
        let mut doc = Document::with_version("1.7");
        let id = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "Arial",
            "Encoding" => "WinAnsiEncoding",
        });
        let used = BTreeSet::from(*b"a");
        assert_eq!(
            embed(&mut doc, &library, id, &used).err(),
            Some(Refusal::Restricted)
        );
        let empty = Library::scan(&[]);
        assert_eq!(
            embed(&mut doc, &empty, id, &used).err(),
            Some(Refusal::NotFound)
        );
    }
}
