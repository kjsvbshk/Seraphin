//! PDF de ejemplo locales para las pruebas y el corpus, localizados por su papel.
//!
//! Los ejemplos reales no se versionan (contienen datos de personas): viven en
//! `docs/examples/` (ignorada por git) o en la carpeta de `SP_EXAMPLES_DIR`. Un manifiesto
//! local `manifest.toml` dentro de esa carpeta asigna cada papel a un archivo:
//!
//! ```toml
//! spreadsheet = "hoja.pdf"       # Excel exportado: 3 páginas, tablas
//! presentation = "diapos.pdf"    # PowerPoint exportado: 16 páginas apaisadas
//! thesis = "tesis.pdf"           # Word, 107 páginas, APA 7
//! manual = "manual.pdf"          # Word, 36 páginas, bloques de código
//! cv1 = "cv-a.pdf"               # Word, 1 página, viñetas
//! cv2 = "cv-b.pdf"               # Word, 1 página, viñetas
//! ```
//!
//! Si falta la carpeta, el manifiesto, el papel o su archivo, la prueba se salta con un aviso
//! `SKIP` en stderr; con `SP_REQUIRE_EXAMPLES=1`, la ausencia hace fallar la prueba.

use std::fmt;
use std::path::{Path, PathBuf};

/// Nombre del manifiesto dentro de la carpeta de ejemplos.
pub const MANIFEST: &str = "manifest.toml";

/// Papel de un PDF de ejemplo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    /// Hoja de cálculo exportada a PDF (3 páginas, tablas con cifras).
    Spreadsheet,
    /// Presentación exportada a PDF (16 páginas apaisadas, imágenes).
    Presentation,
    /// Documento de Word largo (107 páginas, APA 7, ecuaciones e imágenes).
    Thesis,
    /// Manual técnico de Word (36 páginas, bloques de código).
    Manual,
    /// Primer currículum de una página (viñetas, dos columnas).
    Cv1,
    /// Segundo currículum de una página (viñetas, dos columnas).
    Cv2,
}

impl Role {
    /// Todos los papeles, en el orden del manifiesto.
    pub const ALL: [Role; 6] = [
        Role::Spreadsheet,
        Role::Presentation,
        Role::Thesis,
        Role::Manual,
        Role::Cv1,
        Role::Cv2,
    ];

    /// Clave en el manifiesto.
    pub fn key(self) -> &'static str {
        match self {
            Role::Spreadsheet => "spreadsheet",
            Role::Presentation => "presentation",
            Role::Thesis => "thesis",
            Role::Manual => "manual",
            Role::Cv1 => "cv1",
            Role::Cv2 => "cv2",
        }
    }

    /// El papel de una clave del manifiesto.
    pub fn from_key(key: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|r| r.key() == key)
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Carpeta de ejemplos: `SP_EXAMPLES_DIR` o `docs/examples` del repositorio.
pub fn dir() -> PathBuf {
    std::env::var_os("SP_EXAMPLES_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| repo_root().join("docs/examples"))
}

/// `SP_REQUIRE_EXAMPLES=1`: la falta de un ejemplo es un fallo, no un salto.
pub fn required() -> bool {
    std::env::var_os("SP_REQUIRE_EXAMPLES").is_some_and(|v| v == "1")
}

/// Manifiesto leído: papel → archivo, relativo a su carpeta.
#[derive(Debug, Clone)]
pub struct Manifest {
    dir: PathBuf,
    entries: Vec<(Role, String)>,
}

impl Manifest {
    /// Lee `<dir>/manifest.toml`. `Ok(None)` si no existe.
    pub fn load(dir: &Path) -> Result<Option<Manifest>, String> {
        let path = dir.join(MANIFEST);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("no se pudo leer {}: {e}", path.display())),
        };
        let entries = parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Some(Manifest {
            dir: dir.to_path_buf(),
            entries,
        }))
    }

    /// Ruta del archivo de `role`, si el manifiesto lo nombra (exista o no).
    pub fn entry(&self, role: Role) -> Option<PathBuf> {
        self.entries
            .iter()
            .find(|(r, _)| *r == role)
            .map(|(_, f)| self.dir.join(f))
    }

    /// Papeles con su archivo presente en disco, en el orden de [`Role::ALL`].
    pub fn present(&self) -> Vec<(Role, PathBuf)> {
        Role::ALL
            .into_iter()
            .filter_map(|r| self.entry(r).filter(|p| p.is_file()).map(|p| (r, p)))
            .collect()
    }

    /// Papel del archivo `path` según el manifiesto (por su nombre).
    pub fn role_of(&self, path: &Path) -> Option<Role> {
        let name = path.file_name()?;
        self.entries
            .iter()
            .find(|(_, f)| Path::new(f).file_name() == Some(name))
            .map(|(r, _)| *r)
    }
}

/// Analiza un manifiesto: líneas `clave = "archivo"`, comentarios `#` y líneas vacías.
pub fn parse(text: &str) -> Result<Vec<(Role, String)>, String> {
    let mut out: Vec<(Role, String)> = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line_no = n + 1;
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("línea {line_no}: se esperaba clave = \"archivo\""))?;
        let key = key.trim();
        let role = Role::from_key(key)
            .ok_or_else(|| format!("línea {line_no}: papel desconocido {key:?}"))?;
        let rest = value
            .trim()
            .strip_prefix('"')
            .ok_or_else(|| format!("línea {line_no}: el archivo va entre comillas"))?;
        let (file, tail) = rest
            .split_once('"')
            .ok_or_else(|| format!("línea {line_no}: faltan las comillas de cierre"))?;
        let tail = tail.trim();
        if !(tail.is_empty() || tail.starts_with('#')) {
            return Err(format!("línea {line_no}: texto de más tras el archivo"));
        }
        if file.is_empty() {
            return Err(format!("línea {line_no}: archivo vacío"));
        }
        if out.iter().any(|(r, _)| *r == role) {
            return Err(format!("línea {line_no}: papel repetido {key:?}"));
        }
        out.push((role, file.to_owned()));
    }
    Ok(out)
}

/// Ruta del ejemplo de `role`, o el motivo por el que no está.
pub fn find(role: Role) -> Result<PathBuf, String> {
    let dir = dir();
    let manifest = Manifest::load(&dir)?.ok_or_else(|| {
        format!(
            "sin ejemplos locales ({} no existe; crea el manifiesto o define SP_EXAMPLES_DIR)",
            dir.join(MANIFEST).display()
        )
    })?;
    let path = manifest
        .entry(role)
        .ok_or_else(|| format!("el manifiesto de ejemplos no asigna el papel «{role}»"))?;
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!(
            "falta el ejemplo «{role}» ({} no existe)",
            path.display()
        ))
    }
}

/// `true` si están todos los papeles. Si falta alguno, escribe `SKIP` con el motivo y devuelve
/// `false`; con `SP_REQUIRE_EXAMPLES=1`, hace fallar la prueba.
pub fn available(roles: &[Role]) -> bool {
    for &role in roles {
        if let Err(why) = find(role) {
            assert!(!required(), "SP_REQUIRE_EXAMPLES=1: {why}");
            eprintln!("SKIP {why}");
            return false;
        }
    }
    true
}

/// Ruta del ejemplo de `role`. Para usar tras [`skip_unless!`]: si falta, la prueba falla.
pub fn get(role: Role) -> PathBuf {
    match find(role) {
        Ok(p) => p,
        Err(why) => panic!("{why} (¿falta skip_unless!?)"),
    }
}

/// Todos los ejemplos presentes del manifiesto. Si no hay ninguno, escribe `SKIP` y devuelve
/// una lista vacía; con `SP_REQUIRE_EXAMPLES=1`, hace fallar la prueba.
pub fn all_present() -> Vec<(Role, PathBuf)> {
    let dir = dir();
    let present = match Manifest::load(&dir) {
        Ok(Some(m)) => m.present(),
        Ok(None) => Vec::new(),
        Err(why) => {
            assert!(!required(), "SP_REQUIRE_EXAMPLES=1: {why}");
            eprintln!("SKIP {why}");
            return Vec::new();
        }
    };
    if present.is_empty() {
        let why = format!("sin ejemplos locales en {}", dir.display());
        assert!(!required(), "SP_REQUIRE_EXAMPLES=1: {why}");
        eprintln!("SKIP {why}");
    }
    present
}

/// Sale de la prueba (con aviso `SKIP`) si falta alguno de los papeles.
///
/// ```ignore
/// sp_examples::skip_unless!(Role::Spreadsheet, Role::Presentation);
/// ```
#[macro_export]
macro_rules! skip_unless {
    ($($role:expr),+ $(,)?) => {
        if !$crate::available(&[$($role),+]) {
            return;
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_roles_comments_and_blank_lines() {
        let m = parse("# local\n\nspreadsheet = \"a b.pdf\"  # hoja\ncv2=\"c.pdf\"\n");
        assert_eq!(
            m,
            Ok(vec![
                (Role::Spreadsheet, "a b.pdf".to_owned()),
                (Role::Cv2, "c.pdf".to_owned())
            ])
        );
    }

    #[test]
    fn rejects_unknown_repeated_or_unquoted_entries() {
        assert!(parse("otro = \"a.pdf\"").is_err());
        assert!(parse("cv1 = \"a.pdf\"\ncv1 = \"b.pdf\"").is_err());
        assert!(parse("cv1 = a.pdf").is_err());
        assert!(parse("cv1 = \"a.pdf").is_err());
        assert!(parse("cv1 = \"\"").is_err());
        assert!(parse("cv1 = \"a.pdf\" b").is_err());
        assert!(parse("cv1").is_err());
    }

    #[test]
    fn keys_round_trip() {
        for r in Role::ALL {
            assert_eq!(Role::from_key(r.key()), Some(r));
            assert_eq!(r.to_string(), r.key());
        }
    }

    #[test]
    fn manifest_resolves_present_files_and_roles() {
        let tmp = std::env::temp_dir().join(format!("sp-examples-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).ok();
        std::fs::write(tmp.join("a.pdf"), b"%PDF").ok();
        std::fs::write(
            tmp.join(MANIFEST),
            "spreadsheet = \"a.pdf\"\nthesis = \"no.pdf\"\n",
        )
        .ok();
        let m = Manifest::load(&tmp).ok().flatten();
        let missing = Manifest::load(&tmp.join("no-existe"));
        let present = m.as_ref().map(Manifest::present);
        let role = m.as_ref().and_then(|m| m.role_of(Path::new("x/a.pdf")));
        let none = m.as_ref().and_then(|m| m.role_of(Path::new("b.pdf")));
        std::fs::remove_dir_all(&tmp).ok();
        assert_eq!(present, Some(vec![(Role::Spreadsheet, tmp.join("a.pdf"))]));
        assert_eq!(role, Some(Role::Spreadsheet));
        assert_eq!(none, None);
        assert!(matches!(missing, Ok(None)));
    }
}
