# Sesión documental · Primer incremento

Estado de desarrollo del [plan aprobado](2026-12-25-sesion-documental-y-editor.md). Las fases siguen abiertas. Este documento describe el primer incremento; lo que cambió después está en «Estado en 1.4.2».

## Inventario inicial de las 32 entradas

El catálogo se encuentra en `app/src/features/home/tools.ts`. `home/Home.tsx` decide la navegación y `App.tsx` monta la vista. Los trabajos de escritura pasan por `submit_job`, validación de Rust y el enrutador de la cola. Los siguientes grupos indican la ruta actual y el límite que queda por resolver para compartir la sesión.

| Entradas | Vista y operación actual | Integración pendiente |
|---|---|---|
| images-to-pdf | images, conversión con el registro | Incorporar el PDF directamente como revisión |
| doc-to-pdf, sheet-to-pdf, slides-to-pdf, web-to-pdf | convert, to-pdf, registro de conversión | Crear revisiones desde entradas y resolver la unión de grupos |
| pdf-to-word, pdf-to-excel, pdf-to-pptx | convert, from-pdf, registro | Exportar una revisión manteniendo abierto el PDF |
| pdf-to-jpg, pdf-to-png | pdf-to-images, registro | Exportar las páginas de la revisión elegida |
| pdf-ocr | ocr-pdf, Tesseract | Incorporar únicamente el resultado verificado |
| pdf-to-pdfa | docops, PDF/A | Validar la salida después del último cambio |
| merge, split, extract-pages, delete-pages, rotate, organize | organize, operaciones sobre listas | Compartir orden, identidad de páginas y selección de productos |
| view-pdf | viewer, actor de PDFium | Vincular la vista al préstamo de una revisión |
| edit | editor, edición y composición | El borrador en memoria ya reúne páginas, elementos, texto, marcas, numeración y compresión al final. Falta compartirlo con otras pantallas |
| annotate, forms, crop, redact | editor y docops, vistas específicas | Conservar borradores y definir cuándo perder editabilidad. La redacción permanente excluye compresión simultánea |
| watermark, page-numbers, compress | docops, herramientas directas | También disponibles en el editor. Las vistas independientes todavía no comparten la sesión |
| sign, digital-sign | editor, firma visual o con certificado | Distinguir elementos editables de la firma final verificada |
| protect, unlock, flatten | docops, operaciones de protección y aplanado | Revalidar permisos y evitar claves en historial |

## Dónde modificar el editor

- `EditScreen.tsx` monta el guardián y remonta el espacio de trabajo cuando cambia el documento.
- `EditorWorkspace.tsx` aún coordina selección, visor, acciones de páginas, envío y estado de la tarea. El modelo del borrador y su historial permanecen en `store.ts`.
- `tools/catalog.ts` y `tools/labels.ts` agrupan descriptores y mensajes. Las opciones de letra, marcado, redacción y entrega están en `tools/text/FontGroup.tsx`, `tools/marks/MarkGroup.tsx`, `tools/redaction/RedactionGroup.tsx` y `tools/FinishGroup.tsx`.
- `properties/PropertiesPanel.tsx`, `properties/ElementFields.tsx` y `text/InlineText.tsx` controlan el panel lateral y la escritura.
- `elements/` contiene la creación, el pegado y la adaptación al lienzo. `hooks/useEditorShortcuts.ts` mantiene un solo oyente de teclado. `composition/buildCompose.ts` prepara los pasos tipados. Rust valida su orden y limita la composición a 16 pasos.
- `sp-core/src/session.rs` aporta el modelo de revisión, reserva de escritura, cancelación, historial limitado y lectores compartidos. Desde 1.4.0 está conectado al almacenamiento temporal (`session/document.rs`), la cola, IPC y React (`features/session`). No hay recuperación ante caída.

## Verificación reproducible

Antes del cambio pasaron 720 pruebas del frontend. Para reproducir el recorrido nuevo, abrir un PDF con una foto grande en Editar PDF, añadir numeración en Página y elegir compresión en Finalizar. Probar deshacer y rehacer, cancelar el selector de carpeta y volver a guardar. Comparar el original byte a byte, comprobar la numeración de la copia y contar los archivos finales. El ensayo Rust crea su propio PDF sintético.

```powershell
pnpm -C app typecheck
pnpm -C app exec vitest run --pool=threads --maxWorkers=1 --testTimeout=25000
pnpm -C app build
cargo fmt --check
cargo clippy --workspace --all-targets -j 1 -- -D warnings
cargo test -j 1 -p sp-core -p sp-office -p sp-docops --lib
cargo test -j 1 -p sp-core --test jobs
$env:SP_REQUIRE_QPDF = "1"
cargo test -j 1 -p sp-docops --test compose --test compress -- --test-threads=1
$env:SP_REQUIRE_LIBREOFFICE = "1"
cargo test -j 1 -p sp-office --test no_network -- --test-threads=1 --nocapture
$salida = Join-Path target ("session-corpus-" + [guid]::NewGuid().ToString("N"))
cargo run -p sp-corpus --release -j 1 --bin corpus -- docs/examples $salida
```

El arnés de desarrollo del corpus requiere binario y argumentos explícitos. En Windows tiene su propio sondeo de Word, independiente del permiso de la aplicación. Mantener resultados locales en una carpeta nueva. No interpretar el corpus como prueba de ausencia de conexiones.

## Resultados obtenidos

- Frontend con TypeScript estricto y compilación Vite correctos. Pasaron las 736 pruebas de 57 archivos. jsdom avisa sobre el lienzo sin implementación de Canvas y Vite recomienda dividir el paquete principal de 562 kB.
- Rust con formato y Clippy de todo el workspace y todos los objetivos correctos. Pasaron las pruebas de biblioteca de sp-core, sp-docops y sp-office, las 23 de cola, las 7 de composición y las 23 de compresión. El ensayo de numeración más compresión verificó una única salida, original idéntico, numeración legible y reducción de tamaño.
- Las tres pruebas de sp-office con LibreOffice y un servidor de prueba local pasaron. El control positivo respondió. El servicio WebClient no respondió en este equipo, por lo que no se verificó WebDAV mediante rutas UNC. La ausencia de conexiones en los casos ensayados no garantiza aislamiento de todos los motores.
- El corpus local de dos documentos superó los umbrales evaluados con LibreOffice. Word no estaba disponible.
- La prueba de procesos de sp-core y la de limpieza de procesos simulados de Office necesitaron repetirse fuera del entorno restringido de Windows. Ambas pasaron en el segundo intento. No se modificaron las pruebas para omitir esos casos.

## Límites de esta entrega

Quedan pendientes mediciones repetidas de rendimiento de la versión instalada, capturas en ambos temas, revisión con Narrador y escalado, comprobación de conexiones externas por proceso y DNS, pruebas de caída y la matriz de instalación. Los adjuntos de prueba y las rutas privadas no se versionan. No hay cambios de licencia ni dependencias nuevas.

## Estado en 1.4.2

- La sesión ya está conectada (1.4.0) y tiene permisos en la ventana principal (1.4.1).
- Redactar dentro de una sesión exporta una copia y no da por aplicado lo pendiente. La barra avisa de que el documento de la sesión conserva los datos.
- La copia privada conserva el nombre del documento. Al llegar al límite del historial se olvidan los pasos más antiguos.
- Finalizar funciona en unidades sin enlaces físicos, con una copia a un nombre reservado en exclusiva.
- Recargar la interfaz recupera la sesión. Cada revisión conserva página, zoom y pestaña.
- Abrir otro PDF durante la sesión lo deja en Documentos. Los reintentos con otro motor funcionan.
- La pantalla de inicio tiene una zona grande para soltar o elegir archivos y el filtro Principales. El tema se cambia en Ajustes.

Siguen pendientes las fases 6 a 8, «Convertir y unir», los perfiles y atajos, y lo indicado en «Límites de esta entrega».
