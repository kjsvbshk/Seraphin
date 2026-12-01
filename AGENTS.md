# AGENTS.md — Seraphin PDF (Rust + Tauri 2, Windows x64)

## Misión
App de escritorio local para trabajar con PDFs (convertir, organizar, editar, firmar,
proteger, comprimir) con la identidad visual Seraphin. Todo se procesa en el equipo:
ningún archivo ni dato de uso sale del dispositivo.

## Orden de prioridad de las reglas
Cuando dos fuentes choquen, gana la primera:
1. Decisiones del usuario: `docs/superpowers/specs/2026-11-27-seraphin-pdf-design.md` y los
   planes en `docs/superpowers/plans/` (índice: `2026-11-27-indice.md`).
2. Este archivo.
3. Identidad Seraphin: skills `seraphin-marca`, `seraphin-interfaz` (y `seraphin-piezas`
   para piezas gráficas). Mandan sobre cualquier skill genérica de UI.
4. Skills de ingeniería instaladas (`skills-lock.json`): `tauri-*`, `rust-skills`,
   `vercel-react-best-practices`, `accessibility`. Complementan; no reabren decisiones de 1–3.

`docs/superpowers/specs/guia-skills-rust-tauri-agentes-ia.md` es la guía de origen de estas
skills; está escrita para otra app (gestión con SQLite y dinero). Sus reglas de base de
datos, dinero, shadcn/ui, React Hook Form, Zod y TanStack Table **no aplican** aquí salvo
que el spec las incorpore.

## Qué skill cargar
| Tarea | Skills |
|---|---|
| Crear/configurar el proyecto Tauri | `tauri-setup` + `tauri-architecture` |
| Límites frontend ↔ Rust, IPC, estado | `tauri-architecture` |
| Comandos Tauri, estado gestionado, `src-tauri` | `tauri-rust` + `rust-skills` |
| Cualquier `.rs` / `Cargo.toml` (crates `sp-*`) | `rust-skills` |
| Pantallas React, llamadas IPC | `tauri-frontend` + `seraphin-interfaz` + `vercel-react-best-practices` |
| Colores, logo, tipografía, copy | `seraphin-marca` |
| Teclado, foco, contraste, etiquetas | `accessibility` (+ contraste AA de `seraphin-marca`) |
| Añadir un plugin o permiso | `tauri-plugins` + `tauri-security` |
| Revisión de seguridad, CSP, capabilities, rutas | `tauri-security` |
| Pruebas | `tauri-testing` (+ `test-` de `rust-skills`) |
| Instalador, recursos (pdfium, LibreOffice, Tesseract) | `tauri-release` |

Carga solo las necesarias para la tarea.

## Arquitectura
- La lógica vive en crates Rust puros (`crates/sp-*`) sin dependencia de Tauri; `app/src-tauri`
  solo traduce comandos/eventos (adaptadores IPC finos).
- React presenta y captura acciones; nunca procesa archivos ni decide conversiones.
- Comandos con nombre y contrato tipado; nada de un comando genérico «ejecutar».
- Conversión siempre a través de `ConversionEngine` + `Registry`; nunca llamar a LibreOffice,
  Office o PDFium directamente desde comandos o UI.
- PDFium vive en un único hilo actor; el trabajo largo corre en la cola de tareas, fuera del hilo de UI.

## Seguridad (Tauri)
- Capabilities mínimas por ventana en `app/src-tauri/capabilities/`; ningún permiso global de
  fs, shell, http o process «para que funcione».
- Toda ruta que llegue por IPC se canonicaliza y valida en Rust (existe, es archivo, extensión
  esperada); nunca se confía en el frontend.
- CSP restrictiva, sin orígenes remotos. Sin contenido remoto. La ventana oculta de impresión
  HTML/EPUB bloquea toda petición `http(s)`.
- Sin red en tiempo de ejecución: ni telemetría, ni fuentes web, ni comprobación de actualizaciones.
- Sidecars/recursos (pdfium, LibreOffice, Tesseract, libheif) con rutas fijas dentro del paquete.

## Rust
- Toolchain fijada en `rust-toolchain.toml`. `cargo fmt --check` y `cargo clippy --workspace -- -D warnings` limpios.
- Errores tipados (`thiserror`, `SpError`/`ErrorCode`); sin `unwrap`/`expect` en rutas de
  producción salvo invariante documentada.
- `panic = "unwind"` obligatorio en todos los perfiles: la cola de tareas contiene los pánicos de
  los motores con `catch_unwind` (hay un `compile_error!` que lo vigila). Ignora la recomendación
  de `panic = "abort"` de `rust-skills`.
- No bloquear el runtime async: trabajo pesado con `spawn_blocking` o el actor de PDFium.
- Logs con `tracing` a un archivo local; sin contenido de documentos ni contraseñas en logs.

## Frontend
- TypeScript `strict`, sin `any`. Organización por funcionalidad (`app/src/features/*`).
- Estados de carga, vacío, éxito y error en cada pantalla. Navegación por teclado y etiquetas accesibles.
- Solo tokens Seraphin (`app-*`, `brand-*`); nunca colores crudos de Tailwind.

## Licencias
Permitidas: MIT, Apache-2.0, BSD, MPL-2.0; LGPL solo como DLL aparte. Prohibidas: AGPL/GPL
(MuPDF, Ghostscript, Poppler, iText, pdf2docx, OCRmyPDF). Toda dependencia nueva se justifica
y se añade a `THIRD_PARTY_LICENSES.md`.
La licencia propia del proyecto es **GPL-3.0-or-later** (`LICENSE`; decisión del usuario, 2026-11-30);
la regla de dependencias de arriba (permitidas/prohibidas) no cambia.
Aceptadas además (usuario, 2026-11-28) las permisivas que arrastra el OCR: libtiff, libpng
(PNG Reference Library), libjpeg-turbo (IJG) y zlib. Si una dependencia es necesaria y da mejor
funcionamiento con una licencia permisiva no listada, se puede usar dejando constancia.

## Verificación
Prioridad: la integridad de la app; los errores se corrigen a tiempo para no rehacer trabajo
(decisión del usuario, 2026-11-28, por los recursos limitados del equipo).

- **En cada tarea**, solo lo que se toca: tests y `clippy -p <paquete> --all-targets -- -D warnings`
  de los paquetes tocados, `cargo fmt --check`; `pnpm -C app typecheck` y `vitest` si cambia `app/`.
- **Excepciones que se comprueban al momento**, también en sus dependientes:
  - piezas compartidas (`sp-core`, `sp-pdf`, el trait/registro/runner de `sp-convert`, contratos IPC):
    `cargo clippy --workspace` y tests de los paquetes que las usan;
  - lectura o escritura de archivos del usuario: además, sus pruebas de integridad y, si afecta a una
    conversión, la comprobación del corpus (`cargo run -p sp-corpus --release`).
- **Al cerrar cada fase, todo:** `cargo fmt --check`, `cargo clippy --workspace --all-targets --
  -D warnings`, tests de todos los paquetes, `pnpm -C app typecheck`, `vitest`, `pnpm -C app build`,
  corpus y `pnpm -C app tauri build` con prueba del instalador. Ninguna fase se cierra sin esto.
- Compilar con `-j 1` y por paquete mientras el equipo vaya justo de RAM.
- No afirmar que algo pasó sin haberlo ejecutado; informar de lo que se saltó.

## Disciplina de cambios
- El cambio coherente más pequeño; no tocar archivos ajenos a la tarea.
- No añadir dependencias sin explicar por qué.
- Actualizar tests y docs cuando cambie el comportamiento.
- Nunca modificar ni sobrescribir los archivos del usuario ni `docs/examples/`.
- Resumir al terminar: archivos cambiados, decisiones, pruebas ejecutadas y riesgos.
