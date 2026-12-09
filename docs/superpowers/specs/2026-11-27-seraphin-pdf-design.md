# Seraphin PDF — diseño

Fecha: 2026-11-27 · Estado: borrador para aprobación

## 1. Intención

Una app de escritorio propia, con la identidad visual Seraphin, que reúne las herramientas
PDF que ofrece Smallpdf (ver `smallpdf-analisis.md`), pero que **procesa todo en el
equipo**: ningún archivo sale del dispositivo y funciona sin internet. La prioridad
número uno es la **conversión entre formatos y PDF, en ambos sentidos**.

`smallpdf-analisis.md` se usa solo como **inventario de funciones** (qué herramientas,
qué formatos, qué opciones). Smallpdf procesa en sus servidores, así que no hay código ni
motor que reutilizar, y la app **nunca** llama a servicios de Smallpdf.

## 2. Objetivos

- Todas las herramientas del catálogo de Smallpdf excepto las de IA (lista en §6).
- Conversión X → PDF y PDF → Word/Excel/PowerPoint/imagen con calidad útil:
  - PDF → Word: párrafos que fluyen y se pueden editar (no una caja de texto por línea),
    títulos, negrita/cursiva, tamaños y colores, imágenes en su sitio, listas y tablas sencillas.
    Las páginas de formulario (rejilla trazada que domina la página) se escriben fijas: tablas
    con sus bordes reales, texto en marcos, casillas y rayas en su posición. Detalle y medidas en
    `2026-12-08-pdf-a-word-fiel-design.md`.
  - PDF → Excel: las tablas del PDF quedan como celdas reales, una hoja por página o por tabla.
  - PDF → PowerPoint: una diapositiva por página, textos editables en su posición, imágenes y fondos.
- PDFs escaneados: OCR antes de convertir, en los 17 idiomas del análisis.
- Procesar varios archivos a la vez (lote) en las herramientas donde tenga sentido.
- Identidad Seraphin en toda la interfaz (skills `seraphin-marca` y `seraphin-interfaz`).
- **Visor PDF predeterminado de uso diario**: aparece en «Abrir con» y se puede fijar como
  app por defecto para `.pdf`; abre rápido, maneja documentos grandes (100+ páginas) y
  varios documentos a la vez (pestañas); una sola instancia que recibe los archivos que
  Windows le pasa.

## 2.1 Corpus de aceptación (`docs/examples/`)

PDFs reales del usuario. Los que venían de Excel / PowerPoint (hoja de cálculo y presentación)
son **los que más fallan hoy**: son la prioridad del motor PDF → Office.

Contienen datos de personas, así que **no se versionan** (`docs/examples/` está en
`.gitignore`): cada equipo los tiene en local y un manifiesto `docs/examples/manifest.toml`
(también local) asigna cada papel de la tabla a su archivo; `SP_EXAMPLES_DIR` apunta a otra
carpeta. Sin ellos, las pruebas que los usan se saltan con aviso (`SP_REQUIRE_EXAMPLES=1` lo
convierte en fallo). Ver `crates/sp-examples`.

| Papel | Origen | Qué tiene | Criterio de «sale bien» |
|---|---|---|---|
| `spreadsheet` | Excel (vía LibreOffice, fuente Carlito) | 3 páginas: pares etiqueta/valor, tablas con cabecera de color, celdas con fondo por severidad, totales en negrita; pág. 2 = tabla de 12 columnas reducida a la página con texto que se parte en varias líneas por celda | → `.xlsx`: cada tabla en celdas reales; números como números (163, 4.2, 22.2 %), no texto; una celda por valor aunque el texto ocupe varias líneas; colores de fondo, negrita y alineación conservados; anchos de columna razonables; una hoja por página |
| `presentation` | PowerPoint (vía LibreOffice) | 16 páginas apaisadas, ~20 imágenes, Arial | → `.pptx`: 16 diapositivas del tamaño original; títulos y textos como cuadros editables en su sitio; imágenes y fondos en su posición; aspecto visual casi idéntico al PDF |
| `thesis` | Word 365 | 107 páginas, APA 7, Times New Roman, ecuaciones (Cambria Math), 15 imágenes | → `.docx`: párrafos que fluyen, títulos como estilos de título, cursivas/negritas, imágenes en su sitio, tablas como tablas; cabeceras/pies y números de página no repetidos como texto suelto |
| `manual` | Word 365 | 36 páginas, Times/Aptos/Courier (código) | → `.docx`, igual que la tesis; los bloques de código conservan monoespaciado y saltos de línea |
| `cv1`, `cv2` | Word 365 | 1 página, Calibri, viñetas, probablemente maquetación a columnas | → `.docx`: viñetas como listas reales, columnas respetadas, se ve casi igual |
| `CV_EN.pdf` (sin papel) | LaTeX | 2 páginas, fuentes Computer Modern, filetes bajo los títulos, filas «cargo … fecha» | → `.docx`: fluye, mismas páginas, fuentes instaladas equivalentes, filetes como bordes, fechas a la derecha con tabulación (spec 2026-12-08) |
| `DECLARACIÓN JURAMENTADA NUEVO.pdf` (sin papel) | Formulario | 1 página de 720 × 932 pt, rejilla trazada, casillas redondeadas, rayas de escritura, 2 logos | → `.docx`: 1 página fija con tablas de bordes reales, ninguna celda de una letra, posición media ≤ 6 pt (spec 2026-12-08) |

Además, cada PDF debe convertirse **ida y vuelta** (PDF → Office → PDF) sin perder contenido.
La fase 3 termina cuando el `_xls` y el `_ppt` cumplen su criterio y los cuatro de Word
cumplen el suyo, comprobado a ojo por el usuario y con pruebas automáticas que verifiquen
el contenido (texto, número de celdas/diapositivas, tipos numéricos).

## 3. No-objetivos

- Herramientas de IA: asistente, chat con PDF, resumen, traducción, generador de preguntas.
- Cuentas, inicio de sesión, pagos, límites de uso, almacenamiento en la nube, compartir.
- Escáner con cámara (en Smallpdf es una app móvil).
- Solicitar firmas a terceros (el flujo Sign.com de Smallpdf).
- macOS, Linux y móvil en esta versión (el código no debe impedirlos más adelante).

## 4. Anti-objetivos (fallaría aunque "funcione")

- Que algún archivo o dato salga del equipo: ni subidas, ni telemetría, ni analítica.
- Tachar (redactar) que solo dibuje un rectángulo negro encima y deje el texto debajo
  recuperable.
- PDF → Word que entrega una caja de texto por línea: eso es lo que hace LibreOffice y es
  justo lo que se quiere superar.
- Dependencias con licencia AGPL/GPL que obliguen a publicar el código (MuPDF, Ghostscript,
  iText, pdf2docx, Poppler; también OCRmyPDF, que depende de Ghostscript).
- Una interfaz que no se reconozca como Seraphin (colores crudos, acentos azules por defecto).

## 5. Restricciones

- Windows 11 x64, uso personal. Instalador `.exe`/`.msi`.
- 100 % local y sin conexión una vez instalado.
- Solo dependencias con licencias permisivas o débiles (MIT, Apache-2.0, BSD, MPL-2.0).
- Los archivos del usuario no se modifican nunca: siempre se escribe un archivo nuevo.

## 6. Alcance: herramientas

### Convertir (prioridad máxima)
| A PDF | Formatos |
|---|---|
| Documentos | doc, docx, odt, rtf, txt, hwp, epub, pages |
| Hojas de cálculo | xls, xlsx, ods, csv, tsv |
| Presentaciones | ppt, pptx, odp |
| Web | html, htm (archivo local) |
| Imágenes | jpg/jpeg/jfif, png, gif, bmp, tif/tiff, webp, heic (+ avif, svg si sale barato) — opciones: tamaño A4/auto, margen pequeño/ninguno, orientación auto |
| ZIP | se descomprime y cada archivo sigue su ruta |

| Desde PDF | Opciones |
|---|---|
| Word (.docx) | OCR sí/no, idioma |
| Excel (.xlsx) | OCR sí/no, idioma |
| PowerPoint (.pptx) | OCR sí/no, idioma |
| JPG / PNG | renderizar páginas o extraer imágenes incrustadas |
| PDF/A | nivel de conformidad (mínimo PDF/A-2b; otros niveles si el motor lo permite) |
| PDF con OCR | PDF escaneado → PDF con capa de texto buscable |

### Organizar
Unir, dividir (por rangos y una página por archivo), extraer páginas, borrar páginas,
rotar, organizar (reordenar, rotar, borrar e insertar páginas en blanco en una vista de
miniaturas con arrastrar y soltar).

### Editar
Editar PDF (añadir texto, imágenes, dibujos y formas; cambiar texto existente tapándolo y
reescribiéndolo), anotar (resaltar, subrayar, tachar, formas, mano alzada, borrador),
lector/visor, rellenar formularios, recortar, tachar/redactar (eliminación real), marca de
agua (texto o imagen), numerar páginas (6 posiciones, márgenes 10/30/60 pt).

### Firmar y seguridad
Firmar (dibujada, escrita o imagen, colocada en la página; firma digital con certificado
`.pfx` del usuario como fase posterior), proteger con contraseña, desbloquear (con la
contraseña conocida, no para romperla), aplanar.

### Comprimir
Dos niveles: normal y fuerte.

## 7. Enfoques considerados

### Interfaz (elegido: A)
- **A. Tauri 2** — núcleo Rust + interfaz web en WebView2. La identidad Seraphin ya existe
  como tokens CSS/Tailwind y se aplica tal cual; la vista de páginas, arrastrar y soltar y
  la colocación de firmas salen mucho más baratas. **Elegido por el usuario.**
- B. Rust puro (Slint/iced) — sin navegador, pero habría que reescribir la identidad en
  otro sistema y las vistas interactivas cuestan mucho más.
- Descartados: Electron (pesado, sin Rust) y solo consola (no sirve para editar/firmar).

### PDF → Office (elegido: 2)
- 1. Solo LibreOffice — gratis pero una caja de texto por línea; a Excel no sirve.
- **2. Motor propio en Rust** — letras con posición, fuente y tamaño desde PDFium →
  reconstrucción de líneas, párrafos, columnas y tablas → escritura OOXML. Más esfuerzo,
  calidad buena en documentos normales, mejorable con el tiempo, gratis. **Elegido por el
  usuario**. El único respaldo es Word con licencia, y solo para PDF → Word: el importador de
  PDF de LibreOffice usa Poppler (GPL) y se quitó del paquete, así que LibreOffice no convierte
  PDF → Office (actualizado el 2026-11-30).
- 3. SDK comercial local (Apryse, Aspose, Solid) — calidad máxima, miles de USD/año.

## 8. Arquitectura decidida

```
┌──────────────────── Tauri 2 ─────────────────────┐
│ Interfaz: React + Vite + Tailwind v4 + lucide    │  (identidad Seraphin)
│        │ comandos Tauri / eventos de progreso     │
│ Núcleo Rust (workspace de crates)                │
│   pdf-core     abrir, renderizar, extraer, guardar│  PDFium (pdfium-render) + lopdf
│   organize     unir, dividir, rotar, borrar…     │
│   to-pdf       imágenes, html/epub, office        │
│   from-pdf     motor de reconstrucción → docx/xlsx/pptx/imágenes
│   ocr          Tesseract                          │
│   secure       proteger, desbloquear, aplanar     │
│   jobs         cola de tareas, progreso, cancelar │
│ Binarios externos (sidecar)                       │
│   LibreOffice headless (Office → PDF)             │
│   Tesseract + datos de idioma                     │
└───────────────────────────────────────────────────┘
```

- **Modelo de tareas**: cada operación es una tarea con entradas, herramienta y opciones
  (igual que el modelo `tool + options` de Smallpdf, pero local). La interfaz encola tareas,
  recibe eventos de progreso, puede cancelar, y al terminar ofrece abrir o mostrar el archivo.
  Las tareas corren fuera del hilo de la interfaz.
- **Capa de motores (`ConversionEngine`)**: la lógica de conversión no conoce a LibreOffice
  ni a Office directamente. Cada motor implementa una interfaz común (qué conversiones
  soporta, comprobar disponibilidad, convertir con cancelación y tiempo límite). Motores
  iniciales: LibreOffice (Office → PDF), Microsoft Office (Office →
  PDF; respaldo PDF → Word), motor propio de reconstrucción (PDF → Office), PDFium
  (render/extracción), Tesseract (OCR). Añadir un motor nuevo no toca la interfaz ni las tareas.
- **Modos de motor** en Ajustes: *Automático* (el mejor disponible: Office si pasa la
  comprobación, si no LibreOffice), *LibreOffice* y *Microsoft Office*. La app nunca cambia
  de motor por su cuenta sin decirlo: el resultado indica qué motor se usó y, si el motor
  elegido falla, ofrece reintentar con otro: en Office → PDF, con LibreOffice; en PDF → Word,
  con Word si hay licencia (PDF → Excel y PDF → PowerPoint no tienen respaldo). El original
  nunca se toca.
- **Detección de Office real**, no por registro: está instalado, la licencia está activa y
  una conversión de prueba (documento mínimo → PDF) funciona. Se hace en segundo plano al
  arrancar y se guarda en caché hasta que cambie la versión de Office.
- **Validador de resultado** tras cada conversión: el archivo existe, no está vacío, se
  abre con PDFium (o se lee como OOXML válido) y el número de páginas/diapositivas/hojas es
  coherente con la entrada. Si falla, la tarea falla con un error claro, no entrega basura.
- **Archivos temporales** en una carpeta propia por tarea, borrada al terminar o cancelar;
  LibreOffice se lanza con un perfil de usuario aislado para no chocar con una instancia
  abierta del usuario.
- **Errores** con códigos propios equivalentes a los del análisis (contraseña, PDF dañado,
  sin páginas, sin texto, demasiado grande, formato no soportado…) y mensajes en español.
- **Salida**: junto al original con sufijo (`informe-convertido.docx`) o en una carpeta
  elegida; nunca se sobrescribe.
- **Interfaz**: pantalla de inicio con las herramientas agrupadas por categoría (Convertir,
  Organizar, Editar, Firmar y seguridad, Comprimir); arrastrar archivos a la ventana elige
  la herramienta según el tipo; vista de miniaturas para organizar; visor para editar,
  anotar, firmar, recortar y redactar. Tema oscuro por defecto y tema claro.

## 9. Decisiones mías (corregibles)

- Interfaz en React + Vite + Tailwind v4 + lucide-react: es lo que asumen las skills Seraphin.
- **Motor Office → PDF**: LibreOffice **incluido en el instalador** como motor
  garantizado, para que la conversión más importante funcione sin conexión desde el primer
  día. Si Microsoft Office está instalado **y con licencia activa**, la app lo detecta y lo
  usa por automatización (COM) como motor preferido (más fiel), y Word también como respaldo
  de PDF → Word. Comprobado el 2026-11-27: el Office del equipo (Microsoft 365, v16.0.20625)
  exporta a PDF por COM aunque su periodo de prueba caducó (`0xC004F009`), pero no se
  construye sobre eso: puede pasar a solo lectura en cualquier actualización y su uso sin
  licencia no está cubierto por los términos de Microsoft. El usuario puede elegir el motor
  en Ajustes. LibreOffice es MPL-2.0: se incluyen sus avisos de licencia y los de sus
  componentes en un apartado «Licencias de terceros» de la app; el tamaño real del paquete
  se midió al empaquetar el 2026-11-28 (instalador de 138,1 MiB; ~0,64 GB ya instalado). Tesseract sí se incluye, con español e inglés; los demás
  idiomas se instalan desde la propia app copiando el archivo de datos (sin internet: el
  usuario lo aporta, o se incluyen todos si el tamaño es aceptable).
- HTML y EPUB → PDF con la impresión a PDF de WebView2 (ya presente), no con LibreOffice.
- La firma digital con certificado va en una fase posterior a la firma visual.
- «Nada sale del equipo» = los archivos y los datos de uso del usuario. El tráfico propio
  de Windows/WebView2 (actualizaciones del runtime) se acepta: runtime Evergreen, sin
  runtime fijo. Si LibreOffice se usa, se lanza con la comprobación de actualizaciones desactivada.
- Se permiten librerías LGPL si se cargan como DLL aparte (p. ej. libheif + libde265 para
  HEIC). El uso es personal; la regla de licencias deja abierta la opción de distribuir.
- HWP y Apple Pages son de mejor esfuerzo: LibreOffice cuando lo abra; para `.pages`,
  respaldo con la vista previa que trae dentro el archivo. Se avisa al usuario de la calidad.
- Acciones en el menú contextual del Explorador («Convertir a PDF», «Unir PDFs»…): fase
  posterior; en Windows 11 el menú moderno exige registrar la app como paquete con
  identidad, lo que complica el instalador. «Abrir con» y app predeterminada sí van en la fase 1.
- El plan de implementación detalla las fases 1–3 tarea a tarea y deja 4–8 en esquema,
  para detallarlas al llegar.
- Orden de fases (la conversión primero, como pidió el usuario):
  1. Esqueleto Tauri, identidad, cola de tareas, **visor de PDF de uso diario** (pestañas,
     documentos grandes, una sola instancia, registro en «Abrir con» / app predeterminada),
     imágenes ↔ PDF.
  2. Office/HTML/EPUB/ZIP → PDF.
  3. Motor PDF → Excel y PowerPoint primero (los que más fallan), luego Word; validado
     contra el corpus de §2.1.
  4. OCR (PDF buscable y como paso previo a la conversión).
  5. Organizar (unir, dividir, rotar, borrar, extraer, organizar).
  6. Seguridad, numerar, marca de agua, comprimir, aplanar.
  7. Editar, anotar, formularios, recortar, redactar, firmar.
  8. PDF/A y firma digital.

## 10. Lo que queda al constructor

- Crates y versiones concretas (p. ej. pdfium-render, lopdf, docx-rs, rust_xlsxwriter,
  escritura PPTX propia sobre `zip`), y si qpdf entra como librería o binario.
- Algoritmos del motor de reconstrucción (agrupación en líneas/bloques, orden de lectura,
  detección de columnas y tablas) y cómo medir su calidad: se espera un corpus de PDFs de
  prueba variado y comparaciones repetibles.
- Cómo se implementa la redacción real y la compresión (recompresión de imágenes, flujos
  de objetos), respetando los anti-objetivos.
- Detalles de la interfaz dentro de lo que marcan las skills Seraphin.
- Estrategia de pruebas y empaquetado.
