# Editor, fase 5: firma desde una foto — plan de implementación

> **Para quien lo ejecute:** superpowers:executing-plans, tarea a tarea, con TDD.

**Objetivo:** elegir la foto de una firma hecha en papel y obtener solo el trazo, sobre fondo
transparente, lista para colocarla como cualquier otra firma.

**Arquitectura:** la limpieza es una función pura en `sp-docops` (`inkphoto`), con el crate `image`
que ya está en el árbol. `src-tauri` valida la ruta, decodifica con tope de memoria, reduce, llama a
la función y devuelve un PNG como `data:` URL. La interfaz lo trata como una firma dibujada (mismo
camino: `save_signature_image` al guardar). Sin dependencias nuevas.

**Spec:** `docs/superpowers/specs/2026-12-06-editor-unificado-design.md` §5.7 y §6 (fila 5).

## Restricciones globales

- La foto no sale del equipo ni se modifica; ni ella ni su ruta salen en errores o logs.
- Ruta canonicalizada y validada en Rust (local, existe, PNG o JPEG).
- Lado mayor de trabajo: 1600 px. El resultado cumple los topes de `save_signature_image`.
- Decisión del spec: PNG transparente, no trazos vectoriales.

## Review Focus

1. Papel no blanco, con sombra o con degradado de luz: el fondo se estima por zonas.
2. Renglones tenues y motas: se van con la sensibilidad por defecto.
3. Foto sin firma (todo fondo): error claro, no una imagen vacía.
4. Foto enorme o girada por EXIF: tope de memoria y orientación como en las miniaturas.
5. Trazo fino a lápiz: con más sensibilidad se conserva.

---

### Tarea 1: `sp_docops::inkphoto`

**Produce:** `pub enum InkTone { Original, Black, Blue }`, `pub struct CleanOptions { sensitivity: u8, ink: InkTone }`
(sensibilidad 0–100, por defecto 50) y `pub fn clean_signature(photo: &RgbaImage, options: CleanOptions) -> SpResult<RgbaImage>`:
grises → fondo por zonas (percentil alto por celda, interpolado) → oscuridad relativa → opacidad con
borde suave → fuera motas (componentes pequeños) → recorte al trazo con margen.
Sin trazo: `Unsupported` «No se ve ninguna firma en la foto: prueba con más sensibilidad.»

Pruebas (imágenes sintéticas): fondo con degradado + trazo + renglón tenue + mota; papel amarillento;
foto en blanco; tintas; trazo tenue según sensibilidad.

### Tarea 2: comando `clean_signature_photo`

`app/src-tauri/src/signature.rs`: `pub fn clean_photo(path, sensitivity, ink) -> SpResult<CleanedPhoto { data_url, width, height }>`
y su comando; permiso en `build.rs` y `capabilities/default.json`. Pruebas en `tests/signature_commands.rs`.

### Tarea 3: interfaz

`ipc/client.ts` `cleanSignaturePhoto`; en Firmar, origen «Imagen»: «Elegir foto de la firma», «Limpiar el fondo»
(activado), «Sensibilidad», tinta original/negra/azul, vista previa sobre papel con una línea de firma y
«Usar esta firma». Sin limpiar, el camino de siempre.

### Tarea 4: cierre

Verificación de `AGENTS.md`, revisión independiente, resumen.
