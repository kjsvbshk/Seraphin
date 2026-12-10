//! Contraseña del `.pfx` que se borra de memoria al soltarse.

use std::fmt;
use std::sync::atomic::{Ordering, compiler_fence};

/// Contraseña del certificado. Se toma en propiedad (`String`) y, al soltarse, sus bytes (y la
/// capacidad sobrante del búfer) se sobrescriben con ceros. `Debug` no la muestra.
///
/// Quien la recibe por IPC debe convertir su `String` con `Password::from` sin clonarla antes,
/// para que no queden más copias que la que se borra.
pub struct Password(String);

impl From<String> for Password {
    fn from(s: String) -> Self {
        Self(s)
    }
}

impl Password {
    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(***)")
    }
}

impl Drop for Password {
    fn drop(&mut self) {
        // SAFETY: solo se escriben ceros (UTF-8 válido) y la cadena no se vuelve a leer.
        let bytes = unsafe { self.0.as_mut_vec() };
        wipe(bytes);
        for b in bytes.spare_capacity_mut() {
            // SAFETY: `b` apunta a memoria reservada del vector; escribir un u8 es válido.
            unsafe { std::ptr::write_volatile(b.as_mut_ptr(), 0) };
        }
        compiler_fence(Ordering::SeqCst);
    }
}

/// Sobrescribe con el valor por defecto (ceros) sin que el compilador lo elimine.
pub(crate) fn wipe<T: Copy + Default>(buf: &mut [T]) {
    for x in buf.iter_mut() {
        // SAFETY: `x` es una referencia válida a un elemento del búfer.
        unsafe { std::ptr::write_volatile(x, T::default()) };
    }
    compiler_fence(Ordering::SeqCst);
}
