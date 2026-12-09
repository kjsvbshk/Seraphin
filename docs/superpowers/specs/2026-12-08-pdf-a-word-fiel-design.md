# PDF → Word fiel al original — diseño

Fecha: 2026-12-08 (rev. 2, tras la revisión crítica externa y el segundo documento de ejemplo).
Estado: aprobado por el usuario (2026-12-08). Plan:
`docs/superpowers/plans/2026-12-08-pdf-a-word-fiel.md`.

## 1. Intención

El usuario probó PDF → Word con documentos reales. El texto plano sale bien; los documentos con
tablas, imágenes, formularios, encabezados, listas o espaciado propio pierden el formato y se
deforman.

**Meta (decisión del usuario, 2026-12-08):** que el Word resultante se parezca lo más posible al
PDF original, sin dejar de ser texto editable: fidelidad visual con estructura editable, no
fidelidad a cualquier precio.

Esto cambia una prioridad del spec general (`2026-11-27-seraphin-pdf-design.md`): allí mandaba
«párrafos que fluyen». Desde ahora, cuando parecerse al PDF y fluir choquen, **gana parecerse al
PDF**. Lo demás del spec general sigue igual.

**Corpus de este trabajo (decisión del usuario):** los dos PDF de `docs/examples/`. Los documentos
del corpus original (tesis, manual, CV, hoja, presentación) ya no existen.

## 2. Evidencia

Línea base medida con el arnés actual (`corpus.exe` sobre copias de los dos PDF; cada `.docx` se
pasó de vuelta a PDF con LibreOffice y se comparó a ojo con el original).

| Documento | Págs. PDF → Word | Palabras conservadas | Estado |
|---|---|---|---|
| Formulario (`DECLARACIÓN JURAMENTADA NUEVO.pdf`, 1 pág., generado desde Excel) | 1 → 3 | 61 % | Ilegible |
| CV (`CV_EN.pdf`, 2 págs., generado con LaTeX) | 2 → 2 | 100 % | Legible, pero no se parece |

### 2.1 Formulario

1. Toda la página se detecta como **una tabla de 21 × 52** (877 celdas).
2. **El texto se corta por las columnas**: cada glifo va a la columna donde cae su centro, así que
   una frase que cruza columnas angostas queda letra a letra («P / . / E / .»).
3. **Todas las celdas llevan borde**; en el original solo algunos recuadros. Las líneas para
   escribir y las casillas redondeadas desaparecen.
4. **El encabezado queda al final**: logos, título y «Fecha de solicitud» salen tras la tabla.
5. **No se respetan las alturas de fila**: 1 página pasa a 3.

### 2.2 CV

1. **Fuentes**: el PDF usa Computer Modern / Latin Modern, que no están instaladas. El Word lleva
   esos nombres tal cual y el programa sustituye la negrita por una fuente de rótulo muy pesada.
   Es el defecto más visible del documento.
2. **Líneas con texto a la izquierda y a la derecha** («Full-Stack & BI Developer … Nov 2025 –
   Sep 2026»): la fecha sale en un párrafo aparte, alineada a la derecha y **antes** del cargo.
   Es un error de orden de lectura, no solo de aspecto.
3. **Filetes bajo los títulos de sección**: desaparecen.
4. **Cabecera centrada**: el nombre sale a la izquierda y las dos líneas de contacto se funden en
   un párrafo.
5. **Listas**: la sangría es mayor que en el original (720 twips fijos por nivel).
6. **Márgenes y espaciado**: el margen superior crece y el salto de página cae en otro sitio
   («Data Analytics Intern» pasa a la página 2).

El CV demuestra que una misma página mezcla texto que fluye con elementos que dependen de su
posición. Decidir el modo por página entera no basta.

### 2.3 Lo que el motor no tiene hoy (por lectura del código)

Subrayado, tachado, superíndices y subíndices, sangría francesa, interlineado exacto (se escribe
`atLeast`), tabulaciones, filetes y formas, encabezados y pies reales (se borran), notas al pie,
enlaces, imágenes ancladas (siempre en línea) y figuras vectoriales.

## 3. Metas, no metas y anti-metas

**Metas**

- Los dos documentos del corpus se ven como su PDF: mismo número de páginas, cada elemento en su
  sitio, mismos bordes, rellenos, tamaños y espaciado.
- El texto sigue siendo texto real y editable, en el orden de lectura correcto.
- Cada cambio se mide contra los dos documentos antes de darlo por bueno.

**No metas**

- Fidelidad de píxel: Word y el PDF usan motores de composición distintos.
- Gráficos vectoriales complejos como vectores editables (irán como imagen de su zona).
- Cambios en PDF → Excel y PDF → PowerPoint, salvo no empeorarlos.
- Formularios rellenables de Word y valores de campos rellenables del PDF (AcroForm).
- Reconstrucción fiel de **PDF escaneados**: sin documento de ejemplo no se puede medir. Siguen
  como hoy (texto de OCR que fluye). Ver 6.8.
- Encabezados y pies reales, notas al pie y enlaces: quedan diseñados (6.7) pero fuera del
  compromiso de este trabajo hasta tener un documento que los ejercite.

**Anti-metas** (sería un fracaso aunque «funcione»)

- Una página entera como imagen.
- Una caja de texto por línea.
- Mejorar el formulario y empeorar el CV, o al revés.
- Perder palabras o cambiar su orden de lectura.

## 4. Restricciones

- Las de `AGENTS.md`: lógica en crates `sp-*` sin Tauri, conversión por `ConversionEngine` +
  `Registry`, PDFium en su hilo actor, errores tipados, `panic = "unwind"`, sin red.
- Licencias: no usar ni portar código de pdf2docx, MuPDF, Poppler ni otros GPL/AGPL.
- No se prevén dependencias nuevas: el escritor docx es propio (`zip` + XML a mano).
- Equipo justo de RAM: compilar con `-j 1` por paquete, pruebas con `--test-threads=2`.
- `docs/examples/` no se modifica ni se sube a git; todo resultado va a `target/corpus/`.
- El `.docx` debe abrir sin avisos en Word 365 y en LibreOffice.

## 5. Enfoques considerados

- **A. Reparar el motor que fluye.** Editable y natural, pero en formularios siempre se desvía.
- **B. Todo en posición fija.** Casi idéntico, pero incómodo de editar y malo para texto largo.
- **C. Híbrido.** Texto corrido como Word que fluye; lo que depende de su posición, reconstruido
  en su sitio.

**Elegido por el usuario: C.** Tras la revisión externa y el CV, la decisión se toma **por región
dentro de la página**, no por página entera (6.4).

## 6. Diseño

### 6.1 Arquitectura: un modelo de página en el centro

```
PDF → extracción (sp-pdf) → modelo de página (sp-reflow) → escritor docx (sp-ooxml)
                                      ↑
                               medida (sp-corpus)
```

- **`sp-pdf`** solo extrae: glifos, imágenes y trazos con su geometría. Se amplía con lo que hoy
  falta (6.3).
- **`sp-reflow`** construye un **modelo de página independiente de Word**: tamaño de página,
  bloques de texto, tablas, imágenes, formas, coordenadas de cada elemento, orden de lectura y
  orden de pintado como dos cosas distintas, y el modo de cada región. Se prueba sin generar docx.
- **`sp-ooxml`** decide cómo se escribe cada elemento del modelo en Word.
- **Aislamiento:** la detección nueva vive en módulos nuevos de `sp-reflow` que solo usa la ruta
  de Word. Excel y PowerPoint siguen llamando a la detección actual, que no se toca. Sus pruebas
  se ejecutan igualmente al tocar `sp-reflow` o `sp-pdf` (piezas compartidas).

### 6.2 Medir primero

`sp-corpus` se amplía. Por cada PDF de `docs/examples/`: convierte a docx, lo pasa a PDF y compara.

| Medida | Qué comprueba | Cómo |
|---|---|---|
| Integridad textual | No se pierden palabras | Ya existe |
| Orden de lectura | Los bloques mantienen su secuencia | Secuencia de palabras del docx frente a la del PDF (subsecuencia común más larga) |
| Páginas | Mismo número | Ya existe |
| Posición | Cada palabra está donde estaba | Distancia media y máxima entre la posición de cada palabra en el PDF original y en el de ida y vuelta, por página |
| Tablas | No hay celdas rotas | Celdas con una sola letra; filas y columnas por tabla |
| Imágenes | Ni faltan ni se duplican | Recuento por página |
| Texto como texto | Nada se volvió imagen | Cobertura de palabras con capa de texto en el resultado |
| Fidelidad visual | Aspecto general | Diferencia de render por página; hoy sale vacía para docx y hay que activarla |

- Guarda en `target/corpus/` las imágenes de cada página (original, resultado, diferencia).
- **Dos motores de ida y vuelta:** LibreOffice siempre; Word, a través del motor `MsOffice` que ya
  existe, cuando haya licencia activa en el equipo. Si las dos medidas discrepan, el fallo es de
  composición del programa y no de la conversión.
- **Umbrales por documento**, no una nota global: una mejora en uno no compensa una regresión en
  el otro.
- El informe incluye tiempo de conversión por documento; no puede empeorar de forma apreciable.
- El visto bueno final de cada fase lo da el usuario abriendo el resultado en Word.

### 6.3 Extracción que falta en `sp-pdf`

- Geometría de los trazos que hoy llegan como `Other` (al menos: rectángulo redondeado y
  polilínea), para las casillas del formulario.
- Orden de pintado de los glifos respecto a imágenes y trazos, para saber qué queda encima.
- Recorte, rotación y transparencia de las imágenes tal como se pintan; se mantiene la relación de
  aspecto.
- Render de una zona de la página sin su texto (ya existe `render_background_transparent`), para
  las figuras complejas. Se renderiza la zona completa con todo lo que se pinta en ella, de modo
  que no falten ni se dupliquen elementos superpuestos.

### 6.4 Regiones y su modo

La página se parte en **bandas horizontales** (franjas separadas por espacio en blanco o por un
cambio claro de estructura). Cada banda recibe un modo:

- **Fluye**: párrafos, títulos y listas en una o dos columnas. Se escribe como texto normal.
- **Tabla**: región reglada que supera la validación de 6.5. Se escribe como tabla real, dentro
  del flujo.
- **Fiel**: lo que no es ninguna de las dos (recuadros sueltos, texto colocado por posición).

Y la página, según sus bandas:

- **Página que fluye** (el CV): las bandas van una tras otra en el flujo del documento. Los
  elementos con posición propia se resuelven con recursos normales de Word: tabulación derecha para
  «texto … fecha», borde inferior de párrafo para un filete, alineación, sangrías.
- **Página fiel** (el formulario): casi todo son bandas de tabla o fieles. Se reconstruye como
  página fija (6.6).

En caso de duda una banda **fluye**. Los umbrales los fija quien implemente con el corpus.

### 6.5 Tablas: de los trazos a las celdas, con validación

Módulo nuevo, solo para Word. Cinco pasos separados y probados uno a uno:

1. **Segmentos**: trazos y bordes de rellenos normalizados a segmentos horizontales y verticales;
   se cosen las interrupciones pequeñas.
2. **Función de cada segmento**: borde de celda, línea de escritura (segmento horizontal aislado,
   sin verticales que lo cierren), filete decorativo o recuadro suelto. Solo los bordes de celda
   forman rejilla.
3. **Regiones candidatas**: componentes conexas de bordes de celda.
4. **Celdas y texto**: una celda es el rectángulo máximo que ningún segmento cruza (donde no hay
   línea, las posiciones se combinan). Cada línea de texto va **entera** a la celda que la
   contiene; una palabra nunca se parte.
5. **Validación**: la región es tabla solo si es coherente (texto que no cruza bordes, proporción
   razonable de celdas con contenido, sin celdas degeneradas). Si no la supera, **no es tabla**:
   sus trazos pasan a ser formas y su texto, bloques.

Escritura: bordes **por lado de celda** solo donde hay trazo, con su grosor y color; rellenos;
anchos de columna y alturas de fila del PDF; alineación horizontal y vertical. Una línea de
escritura dentro de una tabla es el borde inferior de su celda.

### 6.6 Página fiel

Cada página fiel es una sección propia con el tamaño exacto de la página.

- **Tablas** de 6.5 en su posición, con alturas exactas.
- **Texto fuera de tablas**: un contenedor por **bloque** (nunca por línea), en su posición.
- **Imágenes** ancladas en su coordenada, a su tamaño.
- **Formas simples** (líneas, rectángulos, rectángulos redondeados) como formas de dibujo.
- **Formas complejas**: imagen de su zona (6.3).
- Orden de pintado según el PDF; orden de lectura de arriba abajo y de izquierda a derecha,
  respetando columnas.

**El mecanismo de posicionamiento no se elige en el papel.** Word y LibreOffice interpretan
distinto las tablas flotantes, los marcos (`w:framePr`) y los cuadros de dibujo. Antes de
construir esta parte se hace una **prueba de compatibilidad** (fase 2): un `.docx` mínimo escrito
a mano con una tabla posicionada, un bloque de texto posicionado, una imagen anclada, una forma
con borde y relleno, y una página con los cuatro superpuestos. Se abre en Word 365 y en
LibreOffice, se guarda desde ambos y se vuelve a renderizar. Se adopta el mecanismo que sobreviva
en los dos; si ninguno sirve para algún elemento, se revisa este apartado con el usuario antes de
seguir.

### 6.7 Texto que fluye, con más fidelidad

Comprometido en este trabajo (lo ejercita el CV):

- **Fuentes**: tabla de equivalencias de nombre de fuente del PDF → familia instalada de métricas
  parecidas, con negrita y cursiva como atributos y no como nombre de fuente (p. ej. Computer
  Modern y Latin Modern → una serif instalada). Se comprueba qué fuentes hay en el equipo. Cada
  sustitución queda registrada y, si cambia el aspecto, se avisa al usuario con los avisos que la
  conversión ya tiene. No se incrustan fuentes.
- **Tabulación derecha** para líneas con texto a ambos lados; el orden de lectura es izquierda y
  luego derecha.
- **Filetes** bajo o sobre un párrafo como borde de párrafo.
- **Alineación** por línea (centrado de cabeceras) y saltos de línea que el original tiene.
- **Listas**: sangría y posición de la viñeta medidas del PDF.
- **Interlineado**: múltiplo reconocible (sencillo, 1,15, 1,5, doble) o exacto.
- **Espacio antes y después** y **márgenes** medidos del PDF; **saltos de página** donde los tiene
  el PDF.

Diseñado, pero se construye cuando haya un documento que lo ejercite:

- Sangría francesa, subrayado, tachado, superíndices, subíndices y resaltado.
- Encabezados y pies reales con campo de número de página; «primera página diferente».
- Notas al pie reales cuando el patrón se reconoce con seguridad; si no, texto al pie de página.
- Enlaces del PDF como hipervínculos (requiere extraer las anotaciones de enlace).
- Imágenes con texto alrededor.

### 6.8 Lo que no cambia

- Contrato IPC, pantalla «Desde PDF» y opciones: el modo se decide solo, sin interruptor nuevo.
- **OCR**: las páginas escaneadas siguen como hoy. El modelo de página admite una imagen de fondo
  con texto encima, de modo que un trabajo futuro para escaneados no obligue a rehacerlo.
- Validación de salida, cancelación, progreso, avisos y escritura atómica.

## 7. Fases

Cada fase termina con la verificación de `AGENTS.md` para lo tocado, el corpus completo (los dos
documentos) y la revisión del usuario en Word.

| Fase | Contenido | Se da por buena cuando |
|---|---|---|
| 0 | Medida (6.2) y línea base | Informe con las ocho medidas e imágenes de diferencia de los dos documentos |
| 1 | Fuentes, tabulación derecha, filetes, alineación, listas, márgenes y saltos (6.7) | CV: fecha tras el cargo y en la misma línea, filetes presentes, fuentes legibles, mismo salto de página |
| 2 | Prueba de compatibilidad de posicionamiento (6.6) | Mecanismo elegido con evidencia en Word y LibreOffice |
| 3 | Extracción que falta (6.3), modelo de página (6.1) y tablas con validación (6.5) | Formulario: 0 celdas de una letra, ≥ 99 % de palabras, bordes solo donde los hay |
| 4 | Regiones (6.4) y página fiel (6.6) | Formulario: 1 página, encabezado arriba, casillas y líneas presentes, posición media dentro del umbral |
| 5 | Cierre: verificación completa de fase de `AGENTS.md` e instalador | Todo en verde y visto bueno del usuario |

La fase 1 va primero porque es independiente, de bajo riesgo y deja el CV resuelto pronto. La
fase 2 es una prueba desechable: no entra código de producto hasta tener su resultado.

## 8. Riesgos

- **Word y LibreOffice componen distinto.** Mitigación: prueba de la fase 2, dos motores de ida y
  vuelta y revisión en Word.
- **Fuentes no instaladas.** Mitigación: tabla de equivalencias y aviso (6.7).
- **Región mal clasificada.** Mitigación: la duda va a «fluye», la validación de tablas puede
  rechazar, y el corpus vigila los dos documentos.
- **Corpus de dos documentos.** El diseño queda afinado contra un formulario y un CV. Otros tipos
  (tesis APA, documentos con fotos, escaneados) pueden pedir ajustes; por eso lo que no se puede
  medir hoy queda fuera del compromiso (sección 3).
- **Excel y PowerPoint.** Sin sus documentos de ejemplo solo los protegen sus pruebas unitarias;
  por eso la detección actual no se modifica (6.1).

## 9. Hechos del repositorio que condicionan el plan

- El arnés ya hace la ida y vuelta por LibreOffice, palabras y páginas, y funciona sin manifiesto
  con los PDF que haya en la carpeta. La diferencia visual sale vacía para docx.
- Los umbrales actuales de Word quitan de la referencia las líneas repetidas de cabecera y pie y
  admiten 0,8–1,2× páginas; aquí se exige el mismo número de páginas.
- `PathObj` solo trae caja, tipo (`FilledRect` / `Line` / `Other`), relleno, trazo, grosor y `z`;
  los glifos no llevan `z`.
- Las tablas ya se agrupan por trazos que se tocan (`ruled_specs`); aun así el formulario colapsa
  en una rejilla. La fase 3 empieza diagnosticando por qué.
- El motor `MsOffice` ya sabe convertir docx → PDF con Word si hay licencia.

## 10. Respuesta a la revisión crítica externa

| Observación | Decisión |
|---|---|
| Clasificar por región, no solo por página | Adoptada (6.4). El CV lo confirma |
| Interpretar la función de cada trazo y validar las tablas | Adoptada (6.5) |
| Prueba temprana de compatibilidad Word / LibreOffice | Adoptada (fase 2) |
| Separar orden de lectura y orden de pintado | Adoptada (6.1) y medida (6.2) |
| Fuentes: comprobación y registro de sustituciones | Adoptada (6.7). Es el mayor defecto del CV |
| Métricas de orden, tablas, imágenes y posición | Adoptadas (6.2) |
| Modelo intermedio independiente del docx | Adoptada (6.1) |
| Aislar lo nuevo de Excel y PowerPoint | Adoptada. La detección queda en `sp-reflow` (módulos nuevos) y no en `sp-pdf`, que solo extrae |
| Detalle de recorte, rotación y transparencia de imágenes | Adoptada en la extracción (6.3) |
| Estrategia para PDF escaneados en el diseño inicial | **No adoptada ahora.** No hay documento escaneado en el corpus y mantener el escaneo de fondo toca la anti-meta de «página como imagen»; merece su propia decisión. El modelo queda preparado (6.8) |
| Pruebas con PDF de 50 y 200 páginas | **Parcial.** No hay documentos así; se vigila el tiempo por documento y se mantiene la cancelación |
| Conseguir tres documentos más antes de cerrar el diseño | **No adoptada**: el usuario decidió trabajar con los dos que hay. Lo que no se puede medir queda fuera del compromiso |

## 11. Queda a criterio de quien implemente

- Umbrales de clasificación, tolerancias geométricas y umbrales numéricos de cada medida (tras la
  línea base).
- Estructuras internas del modelo de página y reparto fino entre módulos.
- Contenido exacto de la tabla de equivalencias de fuentes.
