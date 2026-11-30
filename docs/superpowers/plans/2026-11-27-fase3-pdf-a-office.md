# Seraphin PDF · Fase 3 — Motor propio PDF → Excel, PowerPoint y Word — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reconstruir documentos editables desde PDFs con texto (Excel con celdas reales, PowerPoint con textos editables en su sitio, Word con párrafos que fluyen) y cumplir los criterios del corpus `docs/examples/` (spec §2.1).

**Architecture:** Tres capas: (1) **extracción** en `sp-pdf` (glifos con posición/fuente/color, imágenes, rectángulos y líneas); (2) **análisis de maquetación** en `sp-reflow` (palabras → líneas → bloques → orden de lectura; tablas; tipos de valor; títulos, listas, cabeceras/pies); (3) **escritores OOXML** en `sp-ooxml` (xlsx, pptx, docx). `ReflowEngine` (`EngineId::Reflow`) une todo como un `ConversionEngine`. El orden sigue la prioridad del usuario: Excel y PowerPoint primero, Word después.

**Tech Stack:** pdfium-render (extracción de objetos de página), rust_xlsxwriter (xlsx), docx-rs (docx), escritor PPTX propio sobre `zip` + plantillas XML, calamine (leer xlsx en tests), quick-xml.

**Spec:** `docs/superpowers/specs/2026-11-27-seraphin-pdf-design.md` (§2.1 corpus y criterios, §7 enfoque 2)

**Requisito previo:** Fase 1 completa. Fase 2 recomendada (los tests de ida y vuelta PDF → Office → PDF usan LibreOffice; si no está, se saltan).

## Global Constraints

- Todo lo de la Fase 1.
- Unidades internas en puntos PDF (1/72"), origen arriba-izquierda (se convierte desde el origen abajo-izquierda de PDF en la extracción, una sola vez).
- Sin dependencias AGPL/GPL (ni pdf2docx ni similares, ni portar su código).
- PDF sin texto extraíble (escaneado) → `Err(NoText)` con la sugerencia de OCR (el OCR llega en la Fase 4).
- Criterio de terminado de la fase: spec §2.1, verificado por el arnés de la Task 9 y por revisión visual del usuario.

## Review Focus

1. **Texto que ocupa varias líneas dentro de una celda** (pág. 2 del `_xls`: descripción y mitigación partidas en 2–3 líneas) → una sola celda con el texto unido, no varias filas. Test en Task 4.
2. **Números con formato regional** (`22.2%`, `4.2`, `1247`, y en otros PDFs `1.247,5` / `22,2 %`) → valores numéricos con el formato correcto, nunca texto; códigos como `CWE-89`, `A03:2021`, `FSB-01` o fechas `12/05/2026` se quedan como texto. Test en Task 3.
3. **Palabras pegadas por el espaciado del PDF** (`decontraseñas`, `consideradoroto` en la pág. 2 del `_xls`) → las palabras se separan según la distancia real entre glifos, no por los espacios del flujo de texto. Test en Task 2.
4. **Cabeceras, pies y números de página repetidos** en la tesis (107 pp.) → no aparecen como párrafos sueltos en el `.docx`. Test en Task 7.
5. **Fuentes con subconjunto y sin mapa Unicode** (glifos que PDFium devuelve como `\u{FFFD}` o vacío) → no se pierde el documento entero: esos caracteres se cuentan y, si superan el 5 % de la página, se avisa «Parte del texto no se pudo leer; prueba con OCR». Test en Task 1.

---

## Estructura de archivos

```
crates/sp-pdf/src/extract.rs                  PageContent, Glyph, ImageObj, PathObj
crates/sp-reflow/src/{lib,geom,words,lines,blocks,order,tables,values,semantics}.rs
crates/sp-reflow/tests/{words,tables,values,order,semantics}.rs
crates/sp-ooxml/src/{lib,xlsx,pptx,docx,units}.rs
crates/sp-ooxml/src/pptx_templates/            [Content_Types].xml, presentation.xml, slideLayout, theme mínimos
crates/sp-ooxml/tests/{xlsx,pptx,docx}.rs
crates/sp-convert/src/engines/reflow.rs
crates/sp-reflow/src/bin/corpus.rs             arnés del corpus
app/src/features/convert/FromPdf.tsx
```

---

### Task 1: Extracción de contenido de página

**Files:**
- Create: `crates/sp-pdf/src/extract.rs`, `crates/sp-pdf/tests/extract.rs`

**Interfaces:**
- Consumes: `PdfDoc` (Fase 1, Task 4)
- Produces:
  - `struct Rect { x0: f32, y0: f32, x1: f32, y1: f32 }` (pt, origen arriba-izquierda) con `width()`, `height()`, `intersects`, `union`
  - `struct Rgba(u8, u8, u8, u8)`
  - `struct Glyph { ch: char, bbox: Rect, baseline: f32, font: String /* sin prefijo de subconjunto "BCDEEE+" */, size: f32, bold: bool, italic: bool, color: Rgba, rotation_deg: f32 }`
  - `struct ImageObj { bbox: Rect, png: Vec<u8> }`
  - `enum PathKind { FilledRect, Line, Other }`, `struct PathObj { bbox: Rect, kind: PathKind, fill: Option<Rgba>, stroke: Option<Rgba>, stroke_width: f32 }`
  - `struct PageContent { width: f32, height: f32, glyphs: Vec<Glyph>, images: Vec<ImageObj>, paths: Vec<PathObj>, unreadable_ratio: f32 }`
  - `PdfDoc::extract_page(&self, index: usize) -> SpResult<PageContent>`
  - `PdfDoc::render_background(&self, index: usize, width_px: u32, remove: BackgroundRemove) -> SpResult<RgbaImage>` con `BackgroundRemove { text: bool, images: bool, filled_rects: bool }` (renderiza una copia de la página en memoria sin esos objetos)

- [ ] **Step 1: Tests que fallan** (sobre `docs/examples`):
  - `_xls` pág. 0: el texto concatenado contiene `Hallazgos brutos detectados` y `163`; los glifos de `Anexo de Hallazgos` tienen `bold == true` y `size` mayor que los de `Herramienta:`; `font` de esos glifos empieza por `Carlito` (sin `BAAAAA+`)
  - `_xls` pág. 0: hay ≥ 6 `PathObj` `FilledRect` con relleno distinto de blanco, y uno de ellos está bajo el texto `Crítica` con rojo dominante (`r > 150 && g < 80`)
  - `_xls` pág. 0: `Fecha del análisis` tiene `italic == true`
  - `_ppt` pág. 0: `width > height`; ≥ 1 `ImageObj`
  - `manual`: existen glifos con `font` que contiene `Courier`
  - `render_background(0, 800, {text: true, ..})` del `_xls` no contiene píxeles oscuros donde estaba `163` (el texto se quitó) y sí conserva el rojo de `Crítica`
  - `unreadable_ratio == 0.0` en el `_xls`
- [ ] **Step 2:** `cargo test -p sp-pdf --test extract` → FAIL.
- [ ] **Step 3:** Implementar recorriendo `page.objects()` (texto por carácter con `PdfPageTextChar`, `loose_bounds`; imágenes con `get_processed_image`; caminos: un `FilledRect` es un path de 4 segmentos rectos con relleno; `Line` = un segmento o rect con un lado < 1,5 pt). Negrita/cursiva: flags de la fuente, o el nombre contiene `Bold`/`Italic`/`Oblique`, o peso ≥ 600. Rotación desde la matriz.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(sp-pdf): extracción de glifos, imágenes y caminos`.

### Task 2: Palabras, líneas y bloques

**Files:**
- Create: `crates/sp-reflow/src/{lib,geom,words,lines,blocks}.rs`, `crates/sp-reflow/tests/words.rs`

**Interfaces:**
- Consumes: `PageContent`, `Glyph`, `Rect` (Task 1)
- Produces:
  - `struct Span { text: String, bbox: Rect, font: String, size: f32, bold: bool, italic: bool, color: Rgba }` (tramo de estilo uniforme)
  - `struct Word { text: String, bbox: Rect, spans: Vec<Span> }`
  - `struct Line { bbox: Rect, baseline: f32, words: Vec<Word> }` con `fn text(&self) -> String`
  - `struct Block { bbox: Rect, lines: Vec<Line>, align: Align /* Left | Right | Center | Justify */ }`
  - `fn words(glyphs: &[Glyph]) -> Vec<Word>` · `fn lines(words: Vec<Word>) -> Vec<Line>` · `fn blocks(lines: Vec<Line>) -> Vec<Block>`

- [ ] **Step 1: Tests que fallan** (glifos sintéticos + corpus):
  - dos glifos separados por un hueco > 0,25 × `size` → dos palabras; < 0,12 × `size` → misma palabra (entre ambos umbrales decide la mediana de espaciado de la línea)
  - glifos con línea base a ±0,3 × `size` → misma línea; superíndice (tamaño < 0,75 × y elevado) se queda en la línea como span aparte
  - `_xls` pág. 1: `de` y `contraseñas` salen como palabras separadas (`…hashing de contraseñas`, no `decontraseñas`); igual `consideradoroto` → `considerado roto` y `manager(Vault` → `manager (Vault`
  - `_xls` pág. 0: «Hallazgos brutos detectados» y «163» quedan en la misma `Line` (misma línea base) pero en palabras con hueco grande
  - bloques: líneas separadas por > 1,2 × su altura o con cambio de tamaño de fuente > 15 % → bloques distintos; `align` detectado como `Right` para la columna de números del `_xls` pág. 0
- [ ] **Step 2:** `cargo test -p sp-reflow --test words` → FAIL.
- [ ] **Step 3:** Implementar. Ordenar glifos por línea base y x; ignorar el texto del flujo y usar solo geometría para espacios.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(reflow): palabras, líneas y bloques`.

### Task 3: Tipos de valor de celda

**Files:**
- Create: `crates/sp-reflow/src/values.rs`, `crates/sp-reflow/tests/values.rs`

**Interfaces:**
- Produces: `enum CellValue { Number { value: f64, format: String }, Text(String), Empty }`; `fn parse_cell_value(text: &str) -> CellValue`

- [ ] **Step 1: Tests que fallan** (exactos):
  - `"163"` → `Number{163.0, "0"}`; `"1247"` → `Number{1247.0, "0"}`; `"4.2"` → `Number{4.2, "0.0"}`
  - `"22.2%"` → `Number{0.222, "0.0%"}`; `"100.0%"` → `Number{1.0, "0.0%"}`; `"22,2 %"` → `Number{0.222, "0.0%"}`
  - `"1.247,5"` → `Number{1247.5, "#,##0.0"}`; `"1,247.5"` → `Number{1247.5, "#,##0.0"}`; `"-3,5"` → `Number{-3.5, "0.0"}`; `"S/ 1.250,00"` y `"$1,250.00"` → `Number{1250.0, …}` con el símbolo en el formato
  - Texto: `"CWE-89"`, `"A03:2021"`, `"FSB-01"`, `"12/05/2026"`, `"9.8 alto"`, `"0.0.1"`, `""` → `Empty`
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar con reglas explícitas (un único separador decimal; agrupación de miles en bloques de 3), sin heurísticas de locale del sistema.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(reflow): tipos de valor para celdas`.

### Task 4: Detección de tablas

**Files:**
- Create: `crates/sp-reflow/src/tables.rs`, `crates/sp-reflow/tests/tables.rs`

**Interfaces:**
- Consumes: `Line`, `Block` (Task 2), `PathObj` (Task 1), `parse_cell_value` (Task 3)
- Produces:
  - `struct Cell { row: usize, col: usize, rowspan: usize, colspan: usize, text: String /* líneas unidas con '\n' */, spans: Vec<Span>, fill: Option<Rgba>, align: Align, value: CellValue }`
  - `struct Table { bbox: Rect, col_edges: Vec<f32>, row_edges: Vec<f32>, cells: Vec<Cell> }` con `fn rows(&self) -> usize`, `fn cols(&self) -> usize`, `fn cell(&self, r: usize, c: usize) -> Option<&Cell>`
  - `fn detect_tables(lines: &[Line], paths: &[PathObj], page: Rect) -> (Vec<Table>, Vec<Line> /* líneas fuera de tablas */)`

- [ ] **Step 1: Tests que fallan** (corpus `_xls`):
  - pág. 0: tabla de severidad = 7 filas × 3 columnas; `cell(0,0).text == "Severidad"`; `cell(1,0).text == "Crítica"` con `fill` rojo; `cell(1,1).value == Number{4.0,"0"}`; `cell(1,2).value == Number{0.222,"0.0%"}`; `cell(6,0).text == "Total"`
  - pág. 0: «Métricas clave» = tabla de 6 × 2 (etiqueta/valor) detectada por alineación aunque no tenga bordes; `cell(0,1).value == Number{163.0,"0"}`; `cell(4,1).value == Number{4.2,"0.0"}`
  - pág. 0: el título «Anexo de Hallazgos — Análisis SAST» y las líneas «Herramienta: …» quedan fuera de tablas
  - pág. 1: tabla de 19 filas × 12 columnas; cabecera `ID`, `Vulnerabilidad`, `CWE`, `OWASP Top 10`, `Severidad`, `Confianza`, `CVSS v3.1`, `Archivo`, `Línea`, `Categoría Find Security Bugs`, `Descripción`, `Mitigación recomendada`; `cell(1,0).text == "FSB-01"`; `cell(1,6).value == Number{9.8,"0.0"}`; la descripción de FSB-01 es **una** celda que contiene `Construcción dinámica de SQL` y `executeQuery()`
  - pág. 2: 11 filas × 3 columnas; `cell(2,1).value == Number{5.0,"0"}`
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar dos estrategias y quedarse con la que dé más celdas coherentes: **reglada** (aristas de filas/columnas desde bordes de `FilledRect`/`Line`) y **por alineación** (columnas = huecos verticales comunes a ≥ 3 líneas consecutivas; filas = líneas base, uniendo en la misma fila las líneas que no inician columna nueva en la primera columna). Colores de celda: el `FilledRect` que contiene el centro de la celda.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(reflow): detección de tablas regladas y por alineación`.

### Task 5: Escritor XLSX y motor PDF → Excel

**Files:**
- Create: `crates/sp-ooxml/src/{lib,units,xlsx}.rs`, `crates/sp-ooxml/tests/xlsx.rs`, `crates/sp-convert/src/engines/reflow.rs`

**Interfaces:**
- Consumes: `extract_page` (Task 1), `lines`/`blocks` (Task 2), `detect_tables` (Task 4)
- Produces:
  - `struct SheetModel { name: String, items: Vec<SheetItem> }`, `enum SheetItem { Table(Table), TextLine(Line) }` ordenados por `y`
  - `fn write_xlsx(sheets: &[SheetModel], out: &Path) -> SpResult<()>`
  - `struct ReflowEngine { pdf: Arc<PdfService> }` (`EngineId::Reflow`) con `supports(Pdf, Xlsx)` en esta tarea (Pptx y Docx en las siguientes); valida con `Expect::Ooxml`

- [ ] **Step 1: Tests que fallan** (abrir la salida con `calamine`):
  - `_xls` → 3 hojas `Página 1`…`Página 3`
  - hoja 1: existe una celda `Severidad` y, en la fila de `Crítica`, a su derecha `4` (numérico) y `0.222` (numérico con formato `0.0%`); `163`, `127`, `36`, `1247`, `4.2`, `18` son numéricos
  - hoja 1: el título está en una celda con negrita y tamaño > 14 pt; la celda `Crítica` tiene relleno rojo (leer estilos con `quick-xml` del `styles.xml`)
  - hoja 2: 19 filas de tabla; la celda de la descripción de FSB-01 tiene `wrap_text` y contiene `executeQuery()`
  - ancho de columna proporcional al ancho geométrico (columna `Archivo` más ancha que `Línea`)
  - ida y vuelta (si hay LibreOffice): xlsx → PDF contiene todas las palabras del original (≥ 99 % de las palabras)
  - PDF escaneado sin texto (fixture `tests/fixtures/escaneado.pdf`, una imagen) → `Err(NoText)`
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar con `rust_xlsxwriter`: fila de hoja = posición vertical de la tabla/línea (una fila vacía entre elementos separados > 1,5 líneas); conversión de anchos `pt → ancho de carácter` = `pt / 5.25`; estilos (fuente, tamaño, negrita, cursiva, color, relleno, alineación, wrap) desde los spans dominantes de cada celda.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(ooxml): PDF a Excel con celdas reales`.

### Task 6: Escritor PPTX y motor PDF → PowerPoint

**Files:**
- Create: `crates/sp-ooxml/src/pptx.rs`, `crates/sp-ooxml/src/pptx_templates/*`, `crates/sp-ooxml/tests/pptx.rs`
- Modify: `crates/sp-convert/src/engines/reflow.rs` (`supports(Pdf, Pptx)`)

**Interfaces:**
- Consumes: `extract_page`, `render_background` (Task 1), `blocks` (Task 2)
- Produces:
  - `struct SlideModel { width_pt: f32, height_pt: f32, background_png: Vec<u8>, rects: Vec<PathObj /* FilledRect */>, pictures: Vec<ImageObj>, text_boxes: Vec<Block> }`
  - `fn write_pptx(slides: &[SlideModel], out: &Path) -> SpResult<()>` — tamaño de diapositiva = tamaño de página en EMU (`pt × 12700`)

- [ ] **Step 1: Tests que fallan** (leer el pptx con `zip` + `quick-xml`):
  - `_ppt` → 16 diapositivas; `presentation.xml` `sldSz` = tamaño de la página 0 en EMU (±1 EMU por redondeo)
  - en cada diapositiva, el texto de todos los `a:t` concatenado contiene ≥ 98 % de las palabras de esa página del PDF
  - número total de `p:pic` ≥ número total de `ImageObj` extraídos de las 16 páginas
  - cada cuadro de texto conserva fuente (`latin typeface`), tamaño (`sz` = pt × 100) y negrita del span dominante
  - fidelidad visual (si hay LibreOffice): pptx → PDF → render a 600 px; diferencia media absoluta por píxel frente al original < 6 % en cada página
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar: capa de fondo = `render_background(text, images, filled_rects quitados)` a 2× el tamaño en px (solo gráficos vectoriales sobrantes) como imagen a pantalla completa detrás; encima rectángulos como `p:sp` con relleno sólido, imágenes como `p:pic` y cada `Block` como `p:sp` de texto (`wrap="square"`, sin autoajuste, inset 0) con un párrafo por línea.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(ooxml): PDF a PowerPoint con textos editables`.

### Task 7: Semántica de documento — orden de lectura, títulos, listas, cabeceras y pies

**Files:**
- Create: `crates/sp-reflow/src/{order,semantics}.rs`, `crates/sp-reflow/tests/{order,semantics}.rs`

**Interfaces:**
- Consumes: `Block`, `Table` (Tasks 2, 4), `PageContent` (Task 1)
- Produces:
  - `fn reading_order(blocks: Vec<Block>, page: Rect) -> (Vec<Block>, ColumnLayout /* Single | Columns(Vec<Rect>) */)` — XY-cut recursivo por huecos horizontales y verticales
  - `enum DocItem { Heading { level: u8, block: Block }, Paragraph(Block), ListItem { ordered: bool, level: u8, block: Block }, Code(Block), Table(Table), Image(ImageObj), PageBreak }`
  - `fn analyze_document(pages: &[PageContent]) -> SpResult<Vec<DocItem>>` — incluye: quitar cabeceras/pies (texto del 8 % superior/inferior que se repite, normalizando dígitos a `#`, en ≥ 50 % de las páginas), unir párrafos que continúan en la página siguiente (el último no termina en `.:;?!` y el siguiente empieza en minúscula), quitar guiones de corte de línea (`pala-` + `bra` en minúscula → `palabra`), títulos por tamaño (tamaños distintos mayores que el cuerpo → niveles 1..3 de mayor a menor; negrita del tamaño del cuerpo en línea propia → nivel 3), listas por viñeta inicial (`•`, `▪`, `◦`, `-`, `–`, `\u{F0B7}` de Symbol) o numeración (`1.`, `1)`, `a)`), código por fuente monoespaciada (`Courier`, `Consolas`, `Mono`)

- [ ] **Step 1: Tests que fallan:**
  - bloques sintéticos en dos columnas → orden: toda la columna izquierda y luego la derecha; título a todo el ancho encima → primero
  - `thesis`: ningún `Paragraph` cuyo texto sea solo un número (páginas); el texto de la cabecera repetida (si existe) aparece 0 veces; hay ≥ 1 `Heading{level:1}`; ≥ 15 `Image`
  - tesis: proporción de `Paragraph` que terminan sin puntuación y cuyo siguiente `Paragraph` empieza en minúscula < 5 % (párrafos bien unidos)
  - `manual`: existe ≥ 1 `Code` y sus saltos de línea se conservan (`\n` dentro del bloque)
  - `cv1` y `cv2`: ≥ 3 `ListItem` cada uno (viñetas `SymbolMT` reconocidas)
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(reflow): orden de lectura y semántica de documento`.

### Task 8: Escritor DOCX y motor PDF → Word

**Files:**
- Create: `crates/sp-ooxml/src/docx.rs`, `crates/sp-ooxml/tests/docx.rs`
- Modify: `crates/sp-convert/src/engines/reflow.rs` (`supports(Pdf, Docx)`)

**Interfaces:**
- Consumes: `analyze_document` (Task 7), `ColumnLayout` (Task 7)
- Produces: `fn write_docx(items: &[DocItem], page: PageSetup { width_pt, height_pt, margins: Rect, columns: u8 }, out: &Path) -> SpResult<()>`

- [ ] **Step 1: Tests que fallan** (leer `word/document.xml`):
  - tesis → `.docx` con `w:sectPr` de tamaño A4/Carta igual a la página del PDF; ≥ 1 párrafo con `w:pStyle w:val="Heading1"`; 15+ `w:drawing`; ≥ 99 % de las palabras del PDF presentes; ninguna `w:p` cuyo texto sea solo un número de página
  - las cursivas y negritas del PDF salen como `w:i` / `w:b` en sus runs; la fuente `Times New Roman` se conserva en `w:rFonts`
  - manual → los bloques `Code` usan `Courier New` y `w:br` en cada salto de línea
  - CVs → las viñetas se escriben como lista real (`w:numPr`), no como el carácter `•` al principio del texto; si `ColumnLayout::Columns` con 2 columnas que cubren > 60 % de la altura, la sección tiene `w:cols w:num="2"`
  - tablas → `w:tbl` con el mismo número de filas/columnas que `Table`
  - ida y vuelta (si hay LibreOffice): docx → PDF tiene un número de páginas entre 0,8× y 1,2× el original
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar con `docx-rs`: estilos `Heading1..3` definidos en el documento con las fuentes/tamaños detectados; párrafos con alineación del bloque e interlineado de la mediana de la página; imágenes en línea en su posición del flujo con su tamaño original.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(ooxml): PDF a Word con párrafos que fluyen`.

### Task 9: Arnés del corpus y pantalla «Desde PDF»

**Files:**
- Create: `crates/sp-reflow/src/bin/corpus.rs`, `app/src/features/convert/FromPdf.tsx`
- Modify: `app/src/features/home/tools.ts` (activa PDF → Word/Excel/PowerPoint), `crates/sp-convert/src/registry.rs` (respaldo LibreOffice para PDF → Office ya existe desde la Fase 2)

**Interfaces:**
- Consumes: `ReflowEngine` (Tasks 5, 6, 8), `JobsPanel` reintento (Fase 2, Task 6)
- Produces: `cargo run -p sp-reflow --bin corpus -- docs/examples target/corpus` → convierte cada PDF a los formatos de su criterio (`_xls` → xlsx, `_ppt` → pptx, el resto → docx; además todos a docx) y escribe `target/corpus/informe.md` con, por archivo: palabras conservadas (%), tablas/celdas numéricas, diapositivas, diferencia visual media (si hay LibreOffice), avisos

- [ ] **Step 1: Test que falla:** `corpus` termina con código 0 solo si se cumplen los umbrales de §2.1: `_xls` palabras ≥ 99 % y todas las cifras de las tablas numéricas; `_ppt` 16 diapositivas y diferencia visual < 6 %; Word ≥ 99 % palabras y sin números de página sueltos.
- [ ] **Step 2:** Ejecutar → FAIL hasta que las Tasks 5–8 estén ajustadas; iterar sobre los umbrales que fallen (ajustes en `sp-reflow`, con un test nuevo por cada caso corregido).
- [ ] **Step 3:** Pantalla «Desde PDF»: Segmented Word / Excel / PowerPoint / JPG / PNG; Switch «Usar OCR» deshabilitado con la nota «Disponible pronto»; resultado con «Abrir»; en fallo o con un aviso de calidad, botón «Reintentar con LibreOffice».
- [ ] **Step 4:** → `corpus` PASS. **Revisión del usuario:** abrir en Office/LibreOffice los resultados de `target/corpus/` y confirmar que el `_xls` y el `_ppt` cumplen su criterio y los cuatro de Word el suyo. La fase termina con esa confirmación.
- [ ] **Step 5:** Commit `feat: PDF a Office validado contra el corpus`.
