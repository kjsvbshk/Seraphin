# PDF → Word fiel al original — plan de implementación

> **Para quien lo ejecute:** superpowers:executing-plans, tarea a tarea, con TDD. Sin pasos de
> commit: el usuario maneja git.

**Objetivo:** que el `.docx` de PDF → Word se parezca al PDF (mismo número de páginas, cada cosa
en su sitio, bordes, fuentes y espaciado) sin dejar de ser texto editable, medido contra los dos
documentos de `docs/examples/`.

**Arquitectura:** `sp-pdf` extrae; `sp-reflow` (solo su ruta de Word, `semantics` y módulos
nuevos) construye el modelo del documento con regiones y modo; `sp-ooxml/docx` lo escribe;
`sp-corpus` mide. Excel y PowerPoint no cambian: siguen con `detect_tables` y sus modelos.

**Spec:** `docs/superpowers/specs/2026-12-08-pdf-a-word-fiel-design.md` (rev. 2, aprobada
2026-12-08).

## Restricciones globales

- `AGENTS.md` entero: crates sin Tauri, errores tipados, sin `unwrap` en producción,
  `panic = "unwind"`, sin red, PDFium en su hilo actor.
- Sin dependencias nuevas. `winreg` ya está en el árbol (lo usa `sp-office`): se puede añadir a
  otro crate del workspace citándolo.
- `docs/examples/` es de solo lectura y no va a git; las salidas, en `target/corpus/`.
- Compilar con `-j 1`; pruebas con `--test-threads=2`.
- Por tarea: pruebas y `cargo clippy -p <paquete> --all-targets -- -D warnings` de lo tocado y
  `cargo fmt --check`. Tocar `sp-pdf` o `sp-reflow` exige además `cargo clippy --workspace` y las
  pruebas de `sp-ooxml`, `sp-convert` y `sp-corpus`.
- Cada fase cierra con el corpus (`cargo run -p sp-corpus --release -- docs/examples
  target/corpus`) sin regresiones en ninguno de los dos documentos.
- El `.docx` abre sin avisos en LibreOffice (y en Word 365 cuando lo revise el usuario).

## Review Focus

1. **Página que no es formulario ni CV** (texto corrido largo, sin trazos): debe salir igual o
   mejor que hoy. → prueba de no regresión en `sp-reflow/tests/semantics.rs` y en
   `sp-ooxml/tests/docx.rs` (las existentes siguen verdes; ninguna se borra).
2. **Línea «izquierda … derecha» que en realidad son dos columnas de prosa** (dos párrafos lado a
   lado): no debe convertirse en tabulación. → prueba en la tarea 4.
3. **Filete que no está bajo un título** (separador suelto o borde de tabla): no debe pegarse al
   párrafo equivocado ni duplicarse con el borde de una tabla. → prueba en la tarea 5.
4. **Región reglada que no es tabla** (líneas de escritura, recuadro decorativo): la validación la
   rechaza y su texto sigue entero y en orden. → prueba en la tarea 9.
5. **Fuente desconocida o ya instalada** (Calibri, Arial): no se sustituye ni se avisa. → prueba
   en la tarea 3.

---

## Fase 0 — Medir

### Tarea 1: volcado del modelo y medidas nuevas del corpus

**Archivos:**
- Crear: `crates/sp-corpus/src/bin/volcado.rs` (bin `volcado`), `crates/sp-corpus/src/measure.rs`
- Modificar: `crates/sp-corpus/src/lib.rs`, `crates/sp-corpus/Cargo.toml`

**Interfaces — produce:**
- `cargo run -p sp-corpus --bin volcado -- <pdf>`: imprime en stderr, por elemento de
  `DocumentAnalysis.items`, página, tipo, caja y texto (herramienta local; nunca se registra en logs
  de la app).
- `measure::single_letter_cells(docx: &Path) -> SpResult<usize>`: celdas `w:tc` cuyo texto, sin
  blancos, es una sola letra o signo.
- `measure::reading_order(reference: &[String], output: &[String]) -> f64`: longitud de la
  subsecuencia común más larga / referencia (0–1).
- `measure::word_positions(a: &PdfDoc, b: &PdfDoc) -> Vec<Option<(f32, f32)>>`: por página,
  distancia media y máxima (pt) entre cada palabra del original y la misma palabra (misma forma,
  emparejada en orden) en la ida y vuelta; `None` si la página no existe en la ida y vuelta.
- `measure::image_count(docx: &Path) -> SpResult<usize>` (`w:drawing`).
- En el informe, columnas nuevas para docx: orden de lectura, celdas de una letra, imágenes
  (PDF / docx), posición media / máx., y diferencia visual (hoy solo se calcula para pptx).
- `target/corpus/visual/<archivo>-p<N>-{original,resultado,diferencia}.png`.
- Ida y vuelta con Word (`EngineMode::MsOffice`) además de LibreOffice si `MsOfficeEngine` está
  `Ready`; columnas aparte. Sin Word, se informa «sin Word» y no cuenta.

- [ ] **Paso 1:** pruebas en `measure.rs`: `reading_order(["a","b","c"], ["a","c","b"]) ≈ 2/3`;
  `reading_order` idéntico = 1; docx de prueba (escrito con `write_docx` y una tabla de 3 celdas
  «P», «.», «Total») → `single_letter_cells == 2`.
- [ ] **Paso 2:** comprobar que fallan; implementar; pasan.
- [ ] **Paso 3:** ejecutar el corpus y el volcado sobre los dos documentos.

### Tarea 2: línea base

- [ ] **Paso 1:** anotar en la sección «Línea base» de este plan los valores de las dos filas del
  informe y, del volcado, la causa raíz de: la tabla 21 × 52 del formulario; el orden «fecha
  antes del cargo» del CV.
- [ ] **Paso 2:** fijar en `sp-corpus` los umbrales por documento para las fases siguientes
  (sección «Umbrales» de este plan). Sin manifiesto, el papel sale del nombre; se añade un modo
  de umbrales «fiel» para docx: mismas páginas (1,0×), palabras ≥ 99 %, orden ≥ 0,98, celdas de
  una letra = 0.

## Fase 1 — Texto que fluye (CV)

### Tarea 3: fuentes

**Archivos:** modificar `crates/sp-ooxml/src/units.rs`, `crates/sp-ooxml/src/docx.rs`,
`crates/sp-convert/src/engines/reflow.rs`; crear `crates/sp-convert/src/fonts.rs`.

**Interfaces — produce:**
- `sp_ooxml::office_font(pdf_name: &str) -> FontChoice` con
  `pub struct FontChoice { pub family: String, pub bold: bool, pub italic: bool, pub substituted: bool }`.
  Familias TeX → equivalentes de Windows: Computer Modern / Latin Modern roman (`CMR*`, `CMBX*`,
  `CMTI*`, `CMSL*`, `LMRoman*`, `SFRM*`) → `Cambria`; sans (`CMSS*`, `LMSans*`) → `Calibri`;
  mono (`CMTT*`, `LMMono*`) → `Consolas`; Nimbus Roman / TeX Gyre Termes → `Times New Roman`,
  Nimbus Sans / TeX Gyre Heros → `Arial`, Nimbus Mono → `Courier New`. El estilo sale del nombre
  (`BX`, `B`, `Bold` → negrita; `TI`, `SL`, `Italic`, `Oblique` → cursiva) y se suma al del
  glifo. El resto, `font_family` como hoy y `substituted = false`.
- `RunStyle::of` usa `office_font`; `styles_xml` también.
- `sp_convert::fonts::installed_families() -> HashSet<String>` (Windows: valores de
  `HKLM` y `HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts`, nombre sin «(TrueType)» ni
  « & …»; otros sistemas: vacío = no se comprueba).
- Aviso de la conversión, una vez: «Algunas fuentes del PDF no están en este equipo y se
  sustituyeron por otras parecidas.» cuando alguna fuente escrita no está instalada o se
  sustituyó.

- [ ] **Paso 1:** pruebas en `units.rs`: `CMBX12` → (`Cambria`, negrita); `CMTI10` → cursiva;
  `LMRoman10-Bold` → negrita; `CMTT10` → `Consolas`; `Calibri-Bold` → (`Calibri`, negrita,
  `substituted = false`); `ArialMT` → `Arial` sin sustituir.
- [ ] **Paso 2:** prueba de `docx.rs` (en `sp-ooxml/tests/docx.rs`): un tramo en `CMBX12` sale
  con `w:ascii="Cambria"` y `<w:b/>`.
- [ ] **Paso 3:** implementar; pasan; corpus: el CV ya no usa fuentes de rótulo.

### Tarea 4: líneas «izquierda … derecha»

**Archivos:** modificar `crates/sp-reflow/src/semantics.rs` (y un módulo nuevo
`crates/sp-reflow/src/tabbed.rs` si pasa de ~150 líneas); `crates/sp-ooxml/src/docx.rs`.

**Interfaces — produce:**
- Variante nueva `DocItem::Tabbed { rows: Vec<(Line, Line)>, right_edge: f32 }`: filas
  consecutivas cuyo fragmento izquierdo empieza en el borde izquierdo del texto y el derecho
  termina en el borde derecho del texto de la página (±1 em), con el hueco entre ambos ≥ 3 em y
  ambos con ≤ 8 palabras. El orden de lectura de cada fila es izquierda y luego derecha.
- `DocItem::text` de `Tabbed`: cada fila «izquierda derecha», filas con `'\n'`.
- Escritura: un párrafo por fila con `<w:tabs><w:tab w:val="right" w:pos="{ancho útil}"/></w:tabs>`,
  tramos de la izquierda, `<w:tab/>`, tramos de la derecha. El estilo (negrita, cursiva) sale de
  los tramos. El párrafo toma el espacio antes como cualquier otro.

- [ ] **Paso 1:** prueba en `sp-reflow/tests/semantics.rs` con glifos sintéticos: dos filas
  «Cargo … Nov 2025 – Sep 2026» y «Empresa … Bogota» → un `Tabbed` de 2 filas, y su texto en ese
  orden.
- [ ] **Paso 2 (Review Focus 2):** dos párrafos de prosa lado a lado de 5 líneas cada uno → no hay
  `Tabbed`.
- [ ] **Paso 3:** prueba en `sp-ooxml/tests/docx.rs`: `Tabbed` → `w:tab w:val="right"` y el texto
  izquierdo antes que el derecho.
- [ ] **Paso 4:** implementar; pasan; corpus: en el CV la fecha va tras el cargo, en la misma
  línea.

### Tarea 5: filetes

**Archivos:** `crates/sp-reflow/src/semantics.rs`, `crates/sp-ooxml/src/docx.rs`.

**Interfaces — produce:**
- `DocItem::Rule { x0: f32, x1: f32, y: f32, width: f32, color: Rgba }`: trazo horizontal
  (`PathKind::Line` o relleno de ≤ 3 pt de alto) de ≥ 30 % del ancho de la página, fuera de las
  tablas detectadas y que no toca texto. Entra en el orden de lectura por su `y`.
- Escritura: si el elemento anterior es un párrafo de la misma página cuyo borde inferior está
  a ≤ 1,5 × su tamaño de letra por encima del filete, `<w:pBdr><w:bottom w:val="single"
  w:sz="{grosor en octavos de pt}" w:space="{hueco en pt}" w:color="…"/></w:pBdr>` en ese párrafo;
  si no, un párrafo vacío de 1 pt con ese borde.

- [ ] **Paso 1:** pruebas en `semantics.rs`: título + trazo debajo → `Heading` seguido de `Rule`;
  trazo que es borde de una tabla detectada → ningún `Rule` (Review Focus 3).
- [ ] **Paso 2:** prueba en `docx.rs`: `Heading` + `Rule` → el párrafo del título lleva
  `w:pBdr`; `Rule` suelto tras una imagen → párrafo vacío con borde.
- [ ] **Paso 3:** implementar; pasan; corpus: los filetes del CV aparecen.

### Tarea 6: alineación, listas, márgenes y saltos de página

**Archivos:** `crates/sp-ooxml/src/docx.rs`, `crates/sp-reflow/src/semantics.rs`.

**Interfaces — produce:**
- Bloque de una línea cuyo centro dista ≤ 1 em del centro del área de texto y deja ≥ 2 em a cada
  lado → `jc="center"`.
- Bloque centrado o alineado a la derecha de varias líneas → `<w:br/>` entre líneas (no
  refluye).
- `DocItem::ListItem` gana `marker_x: Option<f32>`; el nivel de la lista se escribe con
  `w:ind left = x del texto − margen izquierdo` y `hanging = x del texto − marker_x` (en twips; si
  falta `marker_x`, 360).
- Primer elemento de cada página del PDF (que no continúa un párrafo de la anterior) →
  `<w:pageBreakBefore/>`; desaparece `DocItem::PageBreak` como párrafo con `w:br` (se conserva la
  variante, que ahora marca solo el cambio de página).

- [ ] **Paso 1:** pruebas en `docx.rs`: bloque de una línea centrado → `jc="center"`; bloque
  centrado de 2 líneas → un `w:br`; lista con texto a 14 pt del margen y viñeta a 3 pt → `w:left="280"
  w:hanging="220"`; documento de 2 páginas → el primer párrafo de la 2.ª lleva `w:pageBreakBefore`.
- [ ] **Paso 2:** implementar; pasan; corpus del CV: 2 páginas, «Data Analytics Intern» en la
  página 1, orden ≥ 0,98, posición media mejor que la línea base.
- [ ] **Paso 3:** cierre de fase 1: verificación por tarea de `AGENTS.md` y corpus de los dos
  documentos sin regresión.

## Fase 2 — Prueba de compatibilidad de posicionamiento

### Tarea 7: prototipo desechable

**Archivos:** solo en el directorio temporal de la sesión (no entra en el repositorio).

- [ ] **Paso 1:** escribir a mano tres `.docx` mínimos, uno por mecanismo, cada uno con una tabla
  posicionada, un bloque de texto posicionado, una imagen anclada y un rectángulo redondeado con
  borde y relleno, todo en una página Carta:
  (a) tabla flotante `w:tblpPr` + `w:framePr` + `wp:anchor`;
  (b) todo en `wp:anchor` (cuadros de texto `wps:wsp` con `w:txbxContent`, la tabla dentro de un
  cuadro);
  (c) tabla de página completa sin flotar con alturas exactas como esqueleto, y solo imágenes y
  formas ancladas.
- [ ] **Paso 2:** convertir cada uno a PDF con LibreOffice (y con Word si `MsOfficeEngine` está
  `Ready`), guardarlo desde LibreOffice como `.docx` y volver a convertir.
- [ ] **Paso 3:** medir la posición de cada elemento (volcado de glifos y caminos del PDF) frente a
  la esperada; elegir el mecanismo con menor desplazamiento que sobreviva al guardado. Anotar el
  resultado en la sección «Decisión de posicionamiento» de este plan.

## Fase 3 — Tablas desde los trazos (formulario)

### Tarea 8: extracción que falta

**Archivos:** `crates/sp-pdf/src/content.rs`, `crates/sp-pdf/tests/…` (las existentes de
contenido).

**Interfaces — produce:**
- `PathKind::RoundedRect` (camino cerrado de 4 segmentos rectos y 4 curvas, alineado a los ejes) y
  `PathKind::Polyline` para segmentos rectos encadenados; `PathObj` gana
  `segments: Vec<(f32, f32, f32, f32)>` con los tramos rectos del camino (vacío si es curvo).
- Se decide con el volcado si hace falta el `z` de los glifos; si no hace falta para el
  formulario, no se añade (y se anota aquí).

- [ ] **Paso 1:** prueba con un PDF sintético (creado con `sp_pdf::create`) que tiene un
  rectángulo redondeado y una polilínea → los tipos nuevos con sus segmentos.
- [ ] **Paso 2:** implementar; pasan; `clippy --workspace` y pruebas de `sp-reflow`, `sp-ooxml`,
  `sp-convert` (Excel y PowerPoint no cambian: `PathKind::Other` sigue saliendo para lo demás).

### Tarea 9: rejilla real con validación

**Archivos:** crear `crates/sp-reflow/src/grid.rs` (+ `crates/sp-reflow/tests/grid.rs`);
modificar `crates/sp-reflow/src/semantics.rs` para usarlo en lugar de `detect_tables` en la ruta
de Word.

**Interfaces — produce:**
- `pub fn grid_tables(lines: &[Line], paths: &[PathObj], page: Rect) -> GridResult` con
  `pub struct GridResult { pub tables: Vec<Table>, pub rules: Vec<Rule>, pub shapes: Vec<PathObj>, pub used_lines: Vec<usize> }`.
  `Table` es el tipo existente, con dos campos nuevos para la ruta de Word:
  `borders: Vec<CellBorders>` (por celda: arriba, derecha, abajo, izquierda como
  `Option<(f32 grosor, Rgba)>`) y `exact_rows: bool`. Los constructores existentes ponen bordes
  vacíos y `exact_rows = false` (Excel y PowerPoint no cambian).
- Los cinco pasos del spec §6.5, cada uno una función privada probada aparte: `segments`
  (cose huecos ≤ 2 pt), `classify` (borde de celda / línea de escritura / filete / recuadro),
  `regions` (componentes conexas de bordes), `cells` (rectángulos máximos sin cruzar segmento;
  combinación donde no hay línea; líneas de texto enteras a la celda que las contiene), `validate`
  (ninguna línea de texto cruza un borde vertical de la región; ≥ 10 % de celdas con texto; ninguna
  celda de < 2 pt de lado salvo bordes dobles).

- [ ] **Paso 1:** pruebas con caminos sintéticos: rejilla 3 × 2 → 6 celdas con bordes en los 4
  lados; fila con una línea vertical que falta → celdas combinadas; frase que cruza 3 columnas
  angostas sin línea entre ellas → una celda con la frase entera; línea horizontal aislada bajo
  una etiqueta → línea de escritura (borde inferior de la celda de esa etiqueta si está en una
  tabla, `Rule` si no); recuadro decorativo con texto que cruza su borde → no es tabla, el texto
  sale entero y en orden (Review Focus 4).
- [ ] **Paso 2:** escritura en `docx.rs`: `w:tcBorders` por lado (`nil` donde no hay trazo; sin
  `w:tblBorders` para tablas de rejilla real); `trHeight hRule="exact"` si `exact_rows`.
- [ ] **Paso 3:** implementar; pasan; corpus del formulario: celdas de una letra = 0, palabras
  ≥ 99 %, orden ≥ 0,95; el CV sin regresión.

## Fase 4 — Regiones y página fiel (formulario)

### Tarea 10: modo de página

**Archivos:** `crates/sp-reflow/src/semantics.rs` (o `crates/sp-reflow/src/regions.rs`).

**Interfaces — produce:**
- `DocumentAnalysis` gana `page_modes: Vec<PageMode>` con `enum PageMode { Flow, Fixed }`.
- Bandas horizontales separadas por huecos ≥ 1,5 × la línea típica; una banda es `Fixed` si ≥ 60 %
  de su texto está en tablas de rejilla real o en bloques que se solapan en horizontal con otros de
  la misma banda; la página es `Fixed` si ≥ 50 % de su alto está en bandas fijas. En duda, `Flow`.
- En páginas `Fixed`, los elementos llevan su caja original (ya la llevan) y el orden de lectura
  pasa a ser por bandas, de arriba abajo, y dentro de cada banda de izquierda a derecha (el
  encabezado del formulario queda primero).

- [ ] **Paso 1:** pruebas: página sintética de formulario (rejilla que cubre el 80 %) → `Fixed`;
  página de prosa con una tabla pequeña → `Flow`; página del CV (volcada a un fixture de glifos y
  caminos generado con `sp_pdf::create`) → `Flow`.
- [ ] **Paso 2:** implementar; pasan.

### Tarea 11: escritura de página fiel

**Archivos:** `crates/sp-ooxml/src/docx.rs` (o `crates/sp-ooxml/src/docx_fixed.rs` si pasa de
~400 líneas).

**Interfaces — produce:** con el mecanismo elegido en la tarea 7, cada página `Fixed` es una
sección (`w:sectPr` en el último párrafo de la página) con el tamaño exacto de su página y
márgenes mínimos; tablas, bloques de texto (uno por bloque), imágenes ancladas y formas
(`RoundedRect`, `Line`, `FilledRect`) en su posición; formas complejas como imagen de su zona
renderizada con `render_background_transparent` (pasada desde `reflow.rs`, que tiene el
documento abierto).

- [ ] **Paso 1:** pruebas en `docx.rs`: una página `Fixed` con una tabla, un bloque y una forma →
  una sección con `w:pgSz` de esa página; la forma con `prstGeom prst="roundRect"`; el bloque en
  la posición pedida (± 1 pt).
- [x] **Paso 2:** implementar; pasan; corpus del formulario: 1 página, posición media ≤ 6 pt,
  diferencia visual por debajo de la línea base, casillas presentes; CV sin regresión.

## Fase 5 — Cierre

### Tarea 12: verificación completa

- [x] `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`; pruebas de
  todos los paquetes (`--test-threads=2`); `pnpm -C app typecheck`; `vitest`; `pnpm -C app build`;
  corpus; `pnpm -C app tauri build` y prueba del instalador.
- [x] Actualizar el spec general (§2.1 tabla del corpus y «párrafos que fluyen» → enlace a este
  spec) y `THIRD_PARTY_LICENSES.md` si cambió alguna dependencia de crate.
- [x] Resumen al usuario: archivos, decisiones, pruebas ejecutadas, riesgos y lo que debe revisar
  en Word.

---

## Línea base

Medida el 2026-12-08 (`corpus.exe docs/examples target/corpus`, ida y vuelta con LibreOffice; Word
instalado pero sin licencia activa: sin segunda ida y vuelta).

| Documento | Palabras | Orden | Celdas 1 car. | Imágenes | Págs. | Posición media / máx. (pt) | Dif. visual media / máx. |
|---|---|---|---|---|---|---|---|
| CV_EN.pdf (2 págs.) | 100 % | 0,974 | 0 | 0 / 0 | 2 | 146,6 / 470,2 | 5,73 % / 8,45 % |
| DECLARACIÓN JURAMENTADA NUEVO.pdf (1 pág.) | 61,4 % | 0,421 | 10 | 2 / 2 | 3 | 234,8 / 583,4 | 19,86 % |

Resultado al cerrar la tarea 12 (mismo corpus y ida y vuelta):

| Documento | Palabras | Orden | Celdas 1 car. | Imágenes | Págs. | Posición media / máx. (pt) | Dif. visual media / máx. |
|---|---|---|---|---|---|---|---|
| CV_EN.pdf (2 págs.) | 100 % | 1,000 | 0 | 0 / 0 | 2 | 21,8 / 475,5 | 5,08 % / 9,02 % |
| DECLARACIÓN JURAMENTADA NUEVO.pdf (1 pág.) | 100 % | 0,955 | 0 | 2 / 2 | 1 | 1,3 / 3,4 | 6,67 % |

Causas raíz (volcado):
- **Formulario:** 241 caminos (192 líneas, cada filete pintado dos veces: trazo + relleno fino;
  41 rellenos; 8 `Other` = casillas redondeadas). El marco exterior (verticales en x≈16 y x≈709)
  y las franjas grises de ancho completo conectan todos los trazos en un solo componente, y la
  estrategia reglada agrupa las aristas de todo el componente en una rejilla global de 21 × 52.
  Casi todo el texto cae dentro; el encabezado (logos, título, fecha) queda fuera y se ordena
  después de la tabla.
- **CV:** las líneas «cargo … fecha» se parten en fragmentos (hueco > 1 em); los de la derecha
  forman un bloque alineado a la derecha de 2 líneas que el orden de lectura pone **antes** del
  título de la izquierda (misma `y0`). En la página 2, «Education» sale como tabla por alineación
  3 × 2. Además: fuentes `CMBX12`/`CMR10`… escritas tal cual (Word las sustituye mal), filetes
  descartados, la cabecera centrada se funde en un párrafo, la sangría de las listas es la fija
  de 720 twips.
- El orden de lectura del CV ya pasa (0,974): el defecto de la fecha mueve pocas palabras. La
  posición y la diferencia visual son las medidas que lo reflejan.

## Umbrales

En `sp-corpus` (todos los docx): palabras ≥ 99 %, orden ≥ 0,95, celdas de 1 carácter = 0,
imágenes = las del PDF, páginas = las del PDF (1,0×). Informativos con objetivo por fase:
posición media (CV ≤ 40 pt tras la fase 1; formulario ≤ 6 pt tras la fase 4) y diferencia visual
(por debajo de la línea base en ambos).

## Decisión de posicionamiento

Prototipo de la tarea 7 (2026-12-08, fuera del repositorio): tres `.docx` Carta con una tabla 2×2
en (100, 100)–(400, 160), un bloque de texto en (100, 250), una imagen de 100×50 en (400, 250) y un
rectángulo redondeado de 200×80 en (100, 400). Convertidos con el LibreOffice empaquetado a PDF, y
también guardados por LibreOffice como `.docx` y vueltos a convertir. Word no se pudo probar: está
instalado sin licencia (`MsOfficeEngine` no está `Ready`).

| Mecanismo | Tabla (bordes) | Texto (x / línea base) | Imagen | Forma | Tras guardar en LO |
|---|---|---|---|---|---|
| (a) `w:tblpPr` + `w:framePr` + `wp:anchor` | ±1 pt | 100,1 / 110,6 (fila de 30 pt) | exacta | exacta | igual |
| (b) todo en `wp:anchor` (cuadros de texto) | ±1 pt | igual que (a) | exacta | exacta | igual |
| (c) esqueleto de filas exactas + anclas | +13 pt en vertical | +13 pt | exacta | exacta | igual; página en blanco de más |

**Elegido: (a).** Igual de preciso que (b) y deja las tablas como tablas y el texto como
párrafos (en marcos) que se editan sin abrir cuadros de texto. (c) desplaza todo lo que va en el
flujo por el párrafo que lleva las anclas y añade una página. Riesgo abierto: no se comprobó en
Word; los marcos (`w:framePr`) son de Word 97 y Word los respeta, pero conviene revisarlo a mano
(se dice en el resumen al usuario).
