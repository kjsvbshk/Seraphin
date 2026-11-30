//! Decodificación HEIC/HEIF con libheif (LGPL) cargada en tiempo de ejecución como `heif.dll`
//! (Windows) o `libheif.1.dylib` (macOS).
//!
//! No hay dependencia en tiempo de enlace: si la DLL no está, [`Heif::load`] devuelve `None` y
//! el motor de imágenes deja de soportar HEIC sin afectar al resto de formatos. libheif
//! (con libde265 como decodificador HEVC, también LGPL y también DLL aparte) aplica las
//! transformaciones del contenedor (`irot`, `imir`, `clap`) al decodificar.

use image::RgbImage;
use libloading::Library;
use sp_core::{ErrorCode, SpError, SpResult};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::path::Path;

/// `struct heif_error` de libheif.
#[repr(C)]
struct HeifError {
    code: c_int,
    subcode: c_int,
    message: *const c_char,
}

#[cfg(windows)]
const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
#[cfg(windows)]
const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x0000_1000;
/// Nombre de la biblioteca de libheif en la carpeta del recurso.
#[cfg(windows)]
const LIBHEIF_FILE: &str = "heif.dll";
#[cfg(not(windows))]
const LIBHEIF_FILE: &str = "libheif.1.dylib";
const HEIF_ERROR_OK: c_int = 0;
const HEIF_COLORSPACE_RGB: c_int = 1;
const HEIF_CHROMA_INTERLEAVED_RGBA: c_int = 11;
const HEIF_CHANNEL_INTERLEAVED: c_int = 10;
/// Límite de píxeles decodificables (≈ 400 MP): evita agotar la memoria con archivos hostiles.
const MAX_PIXELS: u64 = 400_000_000;

type Ctx = c_void;
type Handle = c_void;
type Img = c_void;

type AllocCtx = unsafe extern "C" fn() -> *mut Ctx;
type FreeCtx = unsafe extern "C" fn(*mut Ctx);
type ReadMem = unsafe extern "C" fn(*mut Ctx, *const c_void, usize, *const c_void) -> HeifError;
type HandleDim = unsafe extern "C" fn(*const Handle) -> c_int;
type PrimaryHandle = unsafe extern "C" fn(*mut Ctx, *mut *mut Handle) -> HeifError;
type ReleaseHandle = unsafe extern "C" fn(*const Handle);
type Decode =
    unsafe extern "C" fn(*const Handle, *mut *mut Img, c_int, c_int, *const c_void) -> HeifError;
type Dim = unsafe extern "C" fn(*const Img, c_int) -> c_int;
type Plane = unsafe extern "C" fn(*const Img, c_int, *mut c_int) -> *const u8;
type ReleaseImg = unsafe extern "C" fn(*const Img);
type Init = unsafe extern "C" fn(*const c_void) -> HeifError;

/// Funciones de libheif que usamos. Los punteros son válidos mientras viva `_lib`.
pub struct Heif {
    alloc_ctx: AllocCtx,
    free_ctx: FreeCtx,
    read_mem: ReadMem,
    handle_width: HandleDim,
    handle_height: HandleDim,
    primary_handle: PrimaryHandle,
    release_handle: ReleaseHandle,
    decode: Decode,
    width: Dim,
    height: Dim,
    plane: Plane,
    release_img: ReleaseImg,
    _lib: Library,
}

impl std::fmt::Debug for Heif {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Heif").finish_non_exhaustive()
    }
}

/// Libera un recurso de libheif al salir del ámbito.
struct Guard<T: Copy> {
    ptr: T,
    free: unsafe extern "C" fn(T),
}

impl<T: Copy> Drop for Guard<T> {
    fn drop(&mut self) {
        // SAFETY: `ptr` lo devolvió libheif y solo se libera aquí, una vez.
        unsafe { (self.free)(self.ptr) }
    }
}

fn unsupported(detail: &str) -> SpError {
    SpError::with_detail(ErrorCode::Unsupported, format!("HEIC: {detail}"))
}

fn check(what: &str, e: HeifError) -> SpResult<()> {
    if e.code == HEIF_ERROR_OK {
        return Ok(());
    }
    let msg = if e.message.is_null() {
        String::new()
    } else {
        // SAFETY: libheif devuelve una cadena C estática terminada en NUL.
        unsafe { CStr::from_ptr(e.message) }
            .to_string_lossy()
            .into_owned()
    };
    Err(unsupported(&format!("{what}: {msg}")))
}

/// Abre la DLL fijada en `vendor/libheif`. `DLL_LOAD_DIR` hace que `libde265.dll` se busque
/// junto a `heif.dll`.
#[cfg(windows)]
fn open_library(path: &Path) -> Option<Library> {
    // SAFETY: cargar una DLL ejecuta su `DllMain`; es la DLL fijada en `vendor/libheif`.
    let lib = unsafe {
        libloading::os::windows::Library::load_with_flags(
            path,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        )
    };
    lib.ok().map(Into::into)
}

/// Abre la biblioteca fijada en el recurso `libheif`; libde265 se resuelve por su ruta
/// relativa (`@loader_path`) grabada al preparar el recurso.
#[cfg(not(windows))]
fn open_library(path: &Path) -> Option<Library> {
    // SAFETY: cargar la biblioteca ejecuta sus inicializadores; es la fijada en `vendor/libheif`.
    unsafe { Library::new(path) }.ok()
}

impl Heif {
    /// Carga libheif de `dir` (junto a libde265). `None` si no está o no carga.
    pub fn load(dir: &Path) -> Option<Heif> {
        let dll = dir.join(LIBHEIF_FILE);
        if !dll.is_file() {
            return None;
        }
        let dll = std::path::absolute(&dll).ok()?;
        let lib = open_library(&dll)?;
        // SAFETY: las firmas coinciden con `libheif/heif_*.h` (ABI estable de la serie 1.x).
        unsafe {
            macro_rules! sym {
                ($name:literal) => {
                    *lib.get(concat!($name, "\0").as_bytes()).ok()?
                };
            }
            // `heif_init` existe desde libheif 1.13; antes la inicialización era implícita.
            if let Ok(init) = lib.get::<Init>(b"heif_init\0") {
                let _ = init(std::ptr::null());
            }
            Some(Heif {
                alloc_ctx: sym!("heif_context_alloc"),
                free_ctx: sym!("heif_context_free"),
                read_mem: sym!("heif_context_read_from_memory_without_copy"),
                handle_width: sym!("heif_image_handle_get_width"),
                handle_height: sym!("heif_image_handle_get_height"),
                primary_handle: sym!("heif_context_get_primary_image_handle"),
                release_handle: sym!("heif_image_handle_release"),
                decode: sym!("heif_decode_image"),
                width: sym!("heif_image_get_width"),
                height: sym!("heif_image_get_height"),
                plane: sym!("heif_image_get_plane_readonly"),
                release_img: sym!("heif_image_release"),
                _lib: lib,
            })
        }
    }

    /// Decodifica la imagen principal (con `irot`/`imir`/`clap` aplicados). El canal alfa,
    /// si lo hay, se compone sobre blanco.
    pub fn decode_file(&self, path: &Path) -> SpResult<RgbImage> {
        // Se lee en Rust (rutas Unicode de Windows) y libheif trabaja sobre el búfer sin copiarlo;
        // `bytes` se declara antes que el contexto, así que sobrevive a su liberación.
        let bytes = std::fs::read(path)?;
        // SAFETY: cada puntero se usa solo mientras su `Guard` lo mantiene vivo; las firmas se
        // fijaron en `load`.
        unsafe {
            let ctx = (self.alloc_ctx)();
            if ctx.is_null() {
                return Err(SpError::with_detail(
                    ErrorCode::EngineFailed,
                    "libheif: sin memoria",
                ));
            }
            let _ctx = Guard {
                ptr: ctx,
                free: self.free_ctx,
            };
            check(
                "lectura",
                (self.read_mem)(ctx, bytes.as_ptr().cast(), bytes.len(), std::ptr::null()),
            )?;
            let mut handle: *mut Handle = std::ptr::null_mut();
            check("imagen principal", (self.primary_handle)(ctx, &mut handle))?;
            let _handle = Guard {
                ptr: handle.cast_const(),
                free: self.release_handle,
            };
            // Límite de tamaño antes de reservar memoria para los píxeles.
            let (hw, hh) = ((self.handle_width)(handle), (self.handle_height)(handle));
            let too_big = u64::try_from(hw)
                .ok()
                .zip(u64::try_from(hh).ok())
                .is_none_or(|(w, h)| w == 0 || h == 0 || w * h > MAX_PIXELS);
            if too_big {
                return Err(unsupported(
                    "dimensiones inválidas o imagen demasiado grande",
                ));
            }
            let mut img: *mut Img = std::ptr::null_mut();
            // `options` nulo = valores por defecto: se aplican las transformaciones.
            check(
                "decodificación",
                (self.decode)(
                    handle,
                    &mut img,
                    HEIF_COLORSPACE_RGB,
                    HEIF_CHROMA_INTERLEAVED_RGBA,
                    std::ptr::null(),
                ),
            )?;
            let _img = Guard {
                ptr: img.cast_const(),
                free: self.release_img,
            };
            let w = (self.width)(img, HEIF_CHANNEL_INTERLEAVED);
            let h = (self.height)(img, HEIF_CHANNEL_INTERLEAVED);
            let mut stride: c_int = 0;
            let data = (self.plane)(img, HEIF_CHANNEL_INTERLEAVED, &mut stride);
            let (Ok(w), Ok(h), Ok(stride)) = (
                usize::try_from(w),
                usize::try_from(h),
                usize::try_from(stride),
            ) else {
                return Err(unsupported("dimensiones inválidas"));
            };
            if data.is_null() || w == 0 || h == 0 || stride < w * 4 {
                return Err(unsupported("imagen vacía"));
            }
            if (w as u64) * (h as u64) > MAX_PIXELS {
                return Err(unsupported("imagen demasiado grande"));
            }
            // SAFETY: libheif garantiza `stride * h` bytes legibles en el plano.
            let src = std::slice::from_raw_parts(data, stride * h);
            let mut rgb = Vec::with_capacity(w * h * 3);
            for row in src.chunks_exact(stride) {
                for px in row[..w * 4].as_chunks::<4>().0 {
                    let a = u16::from(px[3]);
                    for &c in &px[..3] {
                        // Composición sobre blanco: c·a + 255·(1−a).
                        let v = (u16::from(c) * a + 255 * (255 - a) + 127) / 255;
                        rgb.push(v as u8);
                    }
                }
            }
            RgbImage::from_raw(w as u32, h as u32, rgb)
                .ok_or_else(|| unsupported("tamaño de búfer inesperado"))
        }
    }
}
