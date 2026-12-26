<p align="center">
  <img src="seraphin-favicon/favicon.svg" alt="Logotipo de Seraphin" width="120" height="120">
</p>

<h1 align="center">Seraphin PDF</h1>

<p align="center"><em>Tus PDF, en tu equipo.</em></p>

<p align="center">
  <a href="#descargar-e-instalar-windows"><img alt="Windows 10 y 11 x64" src="https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-722f38?style=flat-square"></a>
  <a href="Cargo.toml"><img alt="Rust" src="https://img.shields.io/badge/Rust-efdfbb?style=flat-square&amp;logo=rust&amp;logoColor=5a252c"></a>
  <a href="app/src-tauri/Cargo.toml"><img alt="Tauri 2" src="https://img.shields.io/badge/Tauri-2-722f38?style=flat-square&amp;logo=tauri&amp;logoColor=efdfbb"></a>
  <a href="LICENSE"><img alt="Licencia GPL-3.0 o posterior" src="https://img.shields.io/badge/licencia-GPL--3.0%2B-722f38?style=flat-square"></a>
  <a href="https://github.com/kjsvbshk/Seraphin/releases/latest"><img alt="Descargar la última versión estable" src="https://img.shields.io/github/v/release/kjsvbshk/Seraphin?style=flat-square&amp;label=descargar&amp;color=722f38"></a>
  <a href="https://github.com/kjsvbshk/Seraphin/actions/workflows/ci.yml"><img alt="Estado de las pruebas" src="https://img.shields.io/github/actions/workflow/status/kjsvbshk/Seraphin/ci.yml?branch=main&amp;style=flat-square&amp;label=pruebas"></a>
  <a href="#privacidad"><img alt="Procesamiento local" src="https://img.shields.io/badge/procesamiento-local-722f38?style=flat-square"></a>
  <a href="#descargar-e-instalar-windows"><img alt="Gratis" src="https://img.shields.io/badge/Gratis-efdfbb?style=flat-square"></a>
</p>

App de escritorio para Windows para trabajar con tus PDF: verlos, convertirlos, leer escaneos con
OCR, organizarlos, editarlos, firmarlos, protegerlos, comprimirlos y archivarlos en PDF/A. El procesamiento es local. Microsoft Office está desactivado al iniciar la app.

## Herramientas

| Grupo | Herramientas |
|---|---|
| Convertir | Imágenes a PDF (JPG, PNG, GIF, BMP, TIFF, WebP, HEIC) · Documento a PDF (Word, ODT, RTF, TXT, HWP, EPUB, Pages, ZIP) · Hoja de cálculo a PDF (Excel, ODS, CSV, TSV) · Presentación a PDF (PowerPoint, ODP) · Web a PDF (HTML) · PDF a Word · PDF a Excel · PDF a PowerPoint · PDF a JPG · PDF a PNG · PDF a PDF/A · PDF con OCR |
| Organizar | Unir · Dividir · Extraer páginas · Borrar páginas · Rotar · Organizar |
| Editar | Ver PDF · Editar PDF · Anotar · Rellenar formularios · Recortar · Redactar · Marca de agua · Numerar páginas |
| Firmar y seguridad | Firmar · Firmar con certificado · Proteger con contraseña · Desbloquear · Aplanar |
| Comprimir | Comprimir |

Los detalles y límites de cada una están más abajo.

## Trabajar sin copias intermedias

En Inicio, suelta archivos en la zona grande o pulsa **Seleccionar archivos**: los PDF se abren en el
visor y lo demás va a su herramienta. **Principales** reúne las seis herramientas más usadas. Puedes marcar
herramientas como favoritas y buscarlas por tarea, por ejemplo
«reducir peso» o «juntar documentos». Las favoritas guardan solo identificadores de herramientas.
Al soltar varios tipos de archivo, elige el grupo con el que quieres empezar. Los PDF se abren
en el visor y los demás archivos compatibles se añaden a sus herramientas. Puedes cancelar
antes de cargarlos. El cuadro de revisión no convierte ni une automáticamente el lote.

En **Inicio → Trabajar en sesión** abre un PDF una sola vez. Cambia de herramienta en la
barra superior, ajusta sus opciones y pulsa **Aplicar a la sesión** (en el editor, **Aplicar
cambios**). Cada paso vuelve al editor con el resultado. Puedes deshacer y rehacer pasos.
Pulsa **Finalizar** en la barra de la sesión y elige una carpeta para crear una copia sin
reemplazar el original. También sirve una memoria USB en exFAT o FAT32.

La sesión mantiene una copia temporal local y recuerda hasta 32 cambios, con un total de 2 GiB de
historial. Al llegar al límite olvida los pasos más antiguos y avisa. Cierra la sesión para
descartar los temporales. No se recuperan al reiniciar.
Si el PDF requiere contraseña de apertura, usa primero **Desbloquear**. Proteger, firmar con
certificado, aplicar una redacción permanente, dividir y convertir a PDF/A, Office o imágenes
exportan copias independientes. La sesión conserva la versión previa a esa exportación:
si exportas una copia redactada, **Finalizar** guarda el documento sin esa redacción.

En **Editar PDF** fuera de una sesión, organiza las páginas, añade texto, marcas o números y elige en **Finalizar**
si quieres comprimir la copia. Puedes cambiar de pestaña y deshacer los cambios antes de pulsar
**Guardar copia**. Si la compresión no reduce el tamaño, quítala y vuelve a guardar sin perder
los demás cambios. La redacción permanente se aplica por separado de la compresión.
Este borrador se limita al editor. Al salir, atiende el aviso de cambios pendientes.

## Privacidad

- **Motores locales por defecto.** Los archivos se procesan en tu equipo con motores incluidos en la app (PDFium,
  LibreOffice, qpdf, Tesseract, libheif). Seraphin no sube documentos a un servidor. Si permites Microsoft Office en Ajustes, ese programa puede solicitar recursos vinculados a internet. El permiso termina al cerrar la app.
- **Sin telemetría.** Seraphin incluye las fuentes y no comprueba actualizaciones. Los idiomas
  adicionales del OCR se importan desde archivos locales. Consulta las [precauciones de red](#sin-red).
  Las carpetas de destino sincronizadas dependen de la configuración del sistema.
- El original nunca se modifica: cada herramienta guarda una copia nueva junto a él (o en la carpeta
  que elijas) sin sobrescribir nada.

## Descargar e instalar (Windows)

1. Descarga de [Releases](../../releases/latest) el instalador `Seraphin-PDF_<versión>_x64-setup.exe`
   y `SHA256SUMS.txt`.
2. Comprueba la huella en PowerShell, en la carpeta de la descarga. Debe coincidir con la de
   `SHA256SUMS.txt`:

   ```powershell
   Get-FileHash .\Seraphin-PDF_1.4.2_x64-setup.exe -Algorithm SHA256
   ```

3. Ejecuta el instalador. **Aún no está firmado**, así que Windows SmartScreen puede decir que
   protegió tu equipo de una app desconocida: pulsa **Más información** → **Ejecutar de todas
   formas**. Se instala solo para tu usuario, sin permisos de administrador, y añade «Seraphin PDF»
   a «Abrir con» para los `.pdf`.

### Requisitos

- **Windows 10 u 11 de 64 bits (x64).** Se prueba en Windows 11.
- **WebView2**, que ya viene con Windows 11 y con los Windows 10 actualizados. Si faltara, el
  instalador lo descarga de Microsoft (es lo único que puede usar la red, y solo durante la
  instalación).
- Unos 700 MB libres (LibreOffice ocupa la mayor parte).
- **Opcional: Microsoft Word con licencia**, solo como respaldo de PDF → Word («Reintentar con
  Word»). Si tienes Office, también puede hacer Office → PDF; si no, lo hace LibreOffice, incluido.

### macOS

Próximamente.

## Sin red

WebView2 trae su propia actividad de fondo (configuración remota, actualizador de componentes e
inicio de sesión silencioso con la cuenta de Windows). La app la apaga con sus argumentos de
navegador: `additionalBrowserArgs` en `app/src-tauri/tauri.conf.json` (ventana principal) y
`BROWSER_ARGS` en `app/src-tauri/src/print_to_pdf.rs` (impresión HTML/EPUB). Las pruebas de
`tests/config.rs` solo comprueban que esos argumentos siguen ahí: al actualizarse el runtime de
WebView2 hay que volver a medir las conexiones de la app compilada. La actualización del propio
runtime es cosa de Windows y queda fuera de la app.

## Compilar desde el código

Las publicaciones las compila `.github/workflows/release.yml` (ver [«Publicar»](#publicar)). Para
hacerlo en tu equipo:

### Requisitos

- Windows 10 u 11 x64 con **Visual Studio 2022 Build Tools** (carga de trabajo «Desarrollo para el escritorio con C++»).
- **Rust** estable (`rust-toolchain.toml` fija el canal `stable-x86_64-pc-windows-msvc`).
- **Node 24** y **pnpm 10**.
- **Git** y PowerShell 5.1 o superior.
- Para compilar el OCR (`tesseract.exe`) y HEIC (`libheif`/`libde265`): un checkout de [vcpkg](https://github.com/microsoft/vcpkg) en el commit indicado en `scripts/fetch-vendor.ps1` y `scripts/fetch-tesseract.ps1`.
- WebView2 viene con Windows 11 (y con los Windows 10 actualizados); el instalador usa el arranque estándar de Tauri si faltara.

### Pasos (en este orden)

```powershell
# 1. Binarios de terceros en vendor/ (PDFium con SHA-256 fijado; libheif/libde265 con vcpkg)
powershell -ExecutionPolicy Bypass -File scripts/fetch-vendor.ps1 -VcpkgRoot <ruta a vcpkg>

# 1b. OCR: Tesseract + Leptonica (vcpkg, un solo .exe estático) y modelos tessdata_fast es/en/osd
#     (~18 MB, descargados con hash fijado) en vendor/tesseract. Mismo checkout de vcpkg que el paso 1.
powershell -ExecutionPolicy Bypass -File scripts/fetch-tesseract.ps1 -VcpkgRoot <ruta a vcpkg>

# 1c. qpdf (ZIP oficial msvc64 con SHA-256 fijado; no usa vcpkg) en vendor/qpdf
powershell -ExecutionPolicy Bypass -File scripts/fetch-qpdf.ps1

# 2. LibreOffice (MSI fijado con SHA-256, extraído sin instalarlo y recortado: ~0,7 GB en vendor/libreoffice)
powershell -ExecutionPolicy Bypass -File scripts/fetch-libreoffice.ps1

# 3. Dependencias del frontend
pnpm -C app install

# 4. Compilar y empaquetar
pnpm -C app tauri build
```

Sin `vendor/tesseract/` (paso 1b) la app no compila: `tauri.conf.json` lo declara como recurso, así
que falla incluso `cargo test -p seraphin-pdf-app`. Lo mismo vale para el resto de `vendor/`.

Las pruebas de `sp-organize` y `sp-docops` que usan qpdf se saltan (con una línea `SKIP`) si falta `vendor/qpdf`;
para exigirlo, `$env:SP_REQUIRE_QPDF=1`.

Las pruebas de PDF/A de `sp-docops` validan cada salida con **veraPDF** (MPL-2.0), que solo se usa en
desarrollo y nunca entra en el paquete: `scripts/fetch-verapdf.ps1` lo deja en `vendor-dev/verapdf/` (necesita
Java 11 o superior ya instalado). Sin él se saltan; para exigirlo, `$env:SP_REQUIRE_VERAPDF=1`; otra ruta del
jar, `$env:SP_VERAPDF_JAR`. Los certificados de prueba de la firma (`tests/fixtures/sign/`, identidades
ficticias) se regeneran con `bash tests/fixtures/sign/generate.sh` y el OpenSSL que trae Git for Windows.

Las pruebas que usan Tesseract se saltan (con una línea `SKIP`) si falta `vendor/tesseract`; para
exigirlo, `$env:SP_REQUIRE_TESSERACT=1`. `bundled_tesseract_reads_text` (`sp-ocr`) usa
`target/release/tesseract` tras `tauri build` (o `SP_BUNDLE_RESOURCES=<carpeta con tesseract/>`), y si
no `vendor/`.

Las pruebas de `sp-office` que usan LibreOffice se saltan si no lo encuentran; para exigirlo (por
ejemplo antes de publicar), ejecútalas con `SP_REQUIRE_LIBREOFFICE=1 cargo test -p sp-office`
(PowerShell: `$env:SP_REQUIRE_LIBREOFFICE=1`). `bundled_libreoffice_converts` usa `target/release/libreoffice`
tras `tauri build` (o `SP_BUNDLE_RESOURCES=<carpeta con libreoffice/>`), y si no `vendor/`.

El instalador NSIS queda en `target/release/bundle/nsis/Seraphin PDF_<versión>_x64-setup.exe`
(instalación por usuario, sin permisos de administrador; registra «Seraphin PDF» como opción de
«Abrir con» para archivos `.pdf`).

Tamaño medido (versión 0.1.0, 2026-11-30, con la Fase 8): instalador de 146,2 MiB (153,3 MB) y unos
669 MiB instalados, de los que LibreOffice ocupa 610 MiB, el ejecutable 21 MiB, Tesseract con sus tres
modelos 20 MiB y qpdf 8 MiB.

Una compilación de publicación se niega a seguir si hay volcados de fallos (`*.dmp`) de LibreOffice en
`vendor/libreoffice/program` (pueden quedar tras las pruebas y contener documentos): se quitan con
`scripts/fetch-libreoffice.ps1 -TrimOnly`.

Notas:

- El ejecutable y las DLL de `vendor/` se enlazan con el CRT estático (`.cargo/config.toml` y el
  triplete `scripts/vcpkg-triplets/x64-windows-seraphin.cmake`): no hace falta el VC++ Redistributable.
  El qpdf oficial sí lo enlaza en dinámico: sus tres DLL viajan en su carpeta, junto a `qpdf.exe`.
- Desarrollo: `pnpm -C app tauri dev`. Pruebas: `cargo test --workspace` y `pnpm -C app test`.
- Ejemplos reales (spec §2.1): no se versionan. Cada equipo pone sus PDF en `docs/examples/` (ignorada
  por git) o en la carpeta de `SP_EXAMPLES_DIR`, con un `manifest.toml` local que asigna los papeles
  `spreadsheet`, `presentation`, `thesis`, `manual`, `cv1` y `cv2` (formato en `crates/sp-examples`).
  Sin ellos, las pruebas que los usan se saltan con aviso; `SP_REQUIRE_EXAMPLES=1` lo convierte en fallo.
- Corpus de aceptación PDF → Office (spec §2.1): `cargo run -p sp-corpus --release -- docs/examples target/corpus`
  escribe `target/corpus/informe.md` y las salidas en `target/corpus/office` e `ida-vuelta`; sale con 0 si
  se cumplen los umbrales. Sin LibreOffice se saltan (con aviso) los de ida y vuelta, salvo con
  `SP_REQUIRE_LIBREOFFICE=1`. `SP_CORPUS_VERBOSE=1` lista en la consola las palabras que faltan.
  La misma comprobación como test (lento, ~2 min; marcado `#[ignore]`): `cargo test -p sp-corpus -- --ignored`.
- Licencias de terceros: ver [«Licencias»](#licencias).

### Iconos y arranque

El original es [favicon.svg](seraphin-favicon/favicon.svg). Para regenerar los recursos de
escritorio desde la raíz, ejecuta `pnpm -C app tauri icon ../seraphin-favicon/favicon.svg --output ../target/seraphin-icons`.
Copia los archivos de nivel superior a `app/src-tauri/icons/`. El ejecutable de Windows utiliza
`icon.ico` con varios tamaños y esquinas transparentes.

Cuando termina la animación «El despertar» y la aplicación está lista, el logo se desplaza
hasta la cabecera. Con movimiento reducido se mantiene el fundido original.

## Motores

- **Automático:** para Office → PDF manda Microsoft Office solo con tu permiso durante la sesión, licencia y prueba satisfactoria,
  si no, **LibreOffice** (empaquetado), que es el motor garantizado. Un `.txt`/`.csv`/`.tsv` que
  empieza por «<» se imprime como texto con LibreOffice.
- **PDF → Word, Excel y PowerPoint:** con el **motor de Seraphin**, propio (extracción con PDFium y
  escritores OOXML), sin programas externos. Word con licencia es un respaldo solo para PDF → Word y
  solo al pedirlo («Reintentar con Word»); no admite PDF protegidos. LibreOffice no convierte
  PDF → Office (su importador usa Poppler, GPL, que no se empaqueta).
- **PDF escaneados:** ver «OCR» más abajo.
- **Microsoft Office** se activa en Ajustes con «Permitir Office durante esta sesión».
  Hasta entonces no se comprueba su licencia ni se inicia una conversión de prueba, incluso al
  volver a detectar los motores. La comprobación se mantiene en memoria. Elige «Desactivar
  Microsoft Office» tras terminar o cancelar las tareas para revocar el permiso.
  Las pruebas que conducen Office de verdad se saltan (con una línea `SKIP`) si la licencia
  no está activa; con `SP_REQUIRE_OFFICE=1` fallan en vez de saltarse (igual que `SP_REQUIRE_LIBREOFFICE=1`).
- **Limitación conocida:** cuando Microsoft Office es el motor activo, puede descargar contenido remoto
  (p. ej. campos `INCLUDEPICTURE`, o vínculos en `.doc`/`.xls`/`.ppt`/ODF). Se mitiga abriendo en solo
  lectura, sin actualizar vínculos (`UpdateLinks=0`), con macros desactivadas (`AutomationSecurity=3`) y,
  en `.docx`/`.xlsx`/`.pptx`, entregando a Office una copia sin relaciones externas (plantilla adjunta,
  imágenes vinculadas…; los hipervínculos se conservan). Para evitar esas solicitudes, mantén
  Microsoft Office desactivado.
- **Tiempo límite:** es por archivo (180 s por defecto, configurable); en un ZIP, cada entrada tiene el
  suyo y una que lo agota se omite con aviso, sin deshacer las demás. Con OCR el plazo corre para
  cada página.
- **Archivos cifrados:** OOXML, ODF y `.doc`/`.xls`/`.ppt` antiguos con contraseña se detectan antes de
  lanzar el motor y dan «El archivo está protegido con contraseña.». El motor de Seraphin pide la
  contraseña de un PDF protegido; Word no recibe PDF cifrados (tampoco los que solo limitan permisos).

## Organizar páginas de PDF

Seis herramientas, en Inicio → «Organizar». Las ejecuta qpdf 12.4.2, incluido en la app, como proceso
aparte. Ningún original se modifica: siempre se escribe un archivo nuevo, junto al original (o en la
carpeta que elijas) y sin sobrescribir nada (`informe-unido (2).pdf`).

| Herramienta | Qué hace | Salida |
|---|---|---|
| Unir | varios PDF en uno, en el orden de la lista | `-unido.pdf` |
| Dividir | un archivo por cada caja de rangos, o uno por página | `-dividido.zip` (`-parte-N.pdf` dentro); un solo rango da `-dividido.pdf` |
| Extraer páginas | las páginas elegidas, en el orden escrito | `-extraido.pdf` |
| Borrar páginas | todas menos las elegidas | `-sin-paginas.pdf` |
| Rotar | gira las páginas que marques | `-rotado.pdf` |
| Organizar | reordena, gira, quita y añade páginas en blanco, también de varios PDF | `-organizado.pdf` |

Los rangos se escriben así: `1-3, 5, 8-` (`5-3` va al revés). En las miniaturas: flechas para
moverte, Espacio o Intro para marcar, R y Mayús+R para girar y, en Organizar, Alt+flechas o arrastrar
para mover y Supr para quitar.

Qué se conserva y qué no:

- Con **un solo PDF de origen** se conservan marcadores, metadatos, formularios y, si lo tenía, la
  protección con contraseña.
- Al **combinar varios** no se conservan los marcadores, adjuntos, título y autor, protección, capas,
  XFA, JavaScript del documento, destinos con nombre ni el etiquetado de accesibilidad; la app avisa
  de lo que afecte a tus archivos.
- Quitar páginas **no es una redacción segura**: con algunos PDF la copia puede llevar datos de las
  páginas quitadas (en marcadores, notas, formularios, adjuntos…). La app avisa en esos casos; revisa
  la copia antes de compartirla.
- Un PDF **firmado** se procesa, pero la firma deja de ser válida en la copia.
- La contraseña de un PDF protegido se pide al añadirlo; no se guarda ni aparece en la línea de
  órdenes ni en los registros.
- Topes: 500 PDF por tarea, 5000 páginas o archivos de salida, y 1,5 GiB de memoria para qpdf.

## Proteger, ajustar y comprimir PDF

Seis herramientas en Inicio: «Proteger con contraseña», «Desbloquear» y «Aplanar» (en «Firmar y
seguridad»), «Numerar páginas» y «Marca de agua» (en «Editar») y «Comprimir». Usan el mismo qpdf
incluido. Trabajan con un PDF por tarea, no modifican el original y guardan una copia nueva junto a
él (o en la carpeta que elijas) sin sobrescribir nada. Con un error o al cancelar no queda ningún
archivo.

| Herramienta | Qué hace | Salida |
|---|---|---|
| Proteger | cifra con AES-256 | `-protegido.pdf` |
| Desbloquear | quita la contraseña y las restricciones | `-desbloqueado.pdf` |
| Aplanar | funde campos y anotaciones con la página | `-aplanado.pdf` |
| Numerar páginas | escribe el número en cada página elegida | `-numerado.pdf` |
| Marca de agua | pone un texto o una imagen encima | `-marca-de-agua.pdf` |
| Comprimir | recomprime imágenes y estructura | `-comprimido.pdf` |

Contraseñas y firmas:

- **Proteger:** la contraseña nueva (de 1 a 127 bytes, sin caracteres de control) sirve para abrir y
  para los permisos; no se añaden restricciones. Si la pierdes no hay forma de recuperarla. Con
  acentos descompuestos, ligaduras o letras de ancho completo otros lectores pueden no aceptarla.
- **Desbloquear** no rompe contraseñas: pide una que el PDF reconozca. Si abre sin contraseña pero
  tiene restricciones, hace falta la de propietario (lo mismo para volver a protegerlo).
- **Aplanar, numerar, marca de agua y comprimir** aceptan un PDF cifrado (piden su contraseña si
  la necesita para abrirse) y la copia **conserva la protección del original**.
- Las contraseñas no van en la línea de órdenes ni a los registros, y no se guardan para
  «Reintentar».
- Un PDF **firmado** se procesa, pero la firma deja de ser válida en la copia.

Límites de **Aplanar** (no es una redacción segura: revisa la copia antes de compartirla):

- De los comentarios que se aplanan queda solo el dibujo: se borran su texto y su autor, también en
  sus notas emergentes y respuestas.
- **Siguen como anotaciones**, con su texto: lo oculto (o en una capa apagada), y las notas o
  resaltados que no traen apariencia que fundir (en documentos con formulario pueden fundirse como
  el resto). La app avisa. También siguen los enlaces, los
  archivos adjuntos y la multimedia.
- No se revisan otras copias del texto que el documento pueda llevar (p. ej. en las etiquetas de
  accesibilidad).
- Los formularios XFA dinámicos se rechazan; en los híbridos se pierde la parte XFA (con aviso).
- Los caracteres que la fuente de un campo no tiene se dibujan con fuentes del sistema sin
  incrustar: en otro equipo pueden verse distintos o faltar.

Límites de **Numerar** y **Marca de agua**:

- Números en negro, Helvetica de 12 puntos, en seis posiciones, a 10, 30 o 60 puntos del borde, como
  «3» o «3 de 12», en todas las páginas o en los rangos que escribas.
- La marca de texto admite de 1 a 100 caracteres de la codificación **WinAnsi** (letras latinas,
  cifras y signos habituales); otros alfabetos y emojis se rechazan diciendo cuáles. Para ellos usa
  una imagen.
- La imagen es PNG o JPEG, de hasta 64 MB y 40 megapíxeles. Una marca más grande que la página se
  recorta.
- Lo añadido va encima del contenido pero **debajo de las anotaciones** (un campo o un sello puede
  taparlo). Helvetica no se incrusta: un PDF/A deja de serlo. En un PDF etiquetado la accesibilidad
  de las páginas modificadas puede perderse (con aviso).
- Se rechazan las páginas con un giro que no sea múltiplo de 90° y, al numerar, aquellas donde el
  número no cabe.

Límites de **Comprimir**:

- Dos niveles: normal (imágenes a 180 ppp como mucho, JPEG 78) y fuerte (110 ppp, JPEG 55). Los
  gráficos planos y las capturas pueden quedar con halos.
- Solo se recomprimen imágenes de 8 bits en gris o RGB (JPEG o Flate). **No se tocan** las CMYK, las
  de paleta, las de blanco y negro, las que llevan máscara de recorte o de color, las de más de
  **16 megapíxeles**, las muy pequeñas, las que ya se ven ampliadas ni aquellas de las que no se puede
  saber a qué tamaño se ven.
- La copia solo se entrega si pesa al menos un **3 % menos**; si no, se dice y no se crea nada.
- Cuando se cambian imágenes, la copia se compara página a página con el original antes de
  entregarla; si no se ve igual (o el
  documento no se puede medir o reescribir con seguridad) solo se optimiza la estructura.
- Entrada de hasta 512 MiB.

**Copias temporales:** al aplanar un formulario o comprimir un PDF cifrado pasan por
`%TEMP%\sp-docops-*` **copias sin cifrar** (las otras operaciones escriben ahí informes con partes
del documento). Lo mismo con las herramientas de la sección siguiente: Redactar (copias aplanadas
sin cifrar e imágenes de las páginas), Rellenar formularios (una copia sin cifrar redibujada y un
JSON con los valores) y Anotar (un JSON con el texto de las notas). Se borran al usarse; si la app
se cierra a la fuerza, se eliminan al volver a arrancar. Las firmas dibujadas o escritas se copian
a `%TEMP%\sp-docops-sig-*` y se borran al cerrar la app (o al arrancar tras una caída).

## Editar, firmar, recortar, redactar, rellenar y anotar

Seis herramientas más en Inicio: «Editar PDF», «Anotar», «Rellenar formularios», «Recortar» y
«Redactar» (en «Editar») y «Firmar» (en «Firmar y seguridad»). Se colocan las cosas sobre la página
con el ratón o con el teclado (Intro sobre la página crea; flechas mueven; Ctrl + flechas cambian el
tamaño; Supr borra) o escribiendo sus medidas en puntos. Igual que las de la sección anterior: un
PDF por tarea, el original no cambia, la copia va junto a él (o a la carpeta que elijas) sin
sobrescribir nada, con un error o al cancelar no queda ningún archivo, un PDF cifrado pide su
contraseña y la copia **conserva la protección**, y una **firma digital** deja de ser válida en la
copia. Salir de la pantalla, abrir otro PDF o **cerrar la ventana** con cambios sin aplicar pide
confirmación dentro de la app (si la página no responde en 3 s, el segundo intento de cerrar cierra).

| Herramienta | Qué hace | Salida |
|---|---|---|
| Editar | añade texto, imágenes, rectángulos, elipses, líneas, flechas y dibujos; «Tapar y reescribir» | `-editado.pdf` |
| Firmar | coloca tu firma (dibujada, escrita o una imagen) en una o varias páginas | `-firmado.pdf` |
| Recortar | deja solo la zona elegida en las páginas que digas | `-recortado.pdf` |
| Redactar | tacha en negro, de verdad, las zonas que marques | `-redactado.pdf` |
| Rellenar formularios | escribe en los campos del PDF; opcionalmente aplana | `-rellenado.pdf` |
| Anotar | añade y quita anotaciones PDF | `-anotado.pdf` |

Límites de **Editar** y **Firmar**:

- El texto nuevo es Helvetica en **WinAnsi** (letras latinas, cifras y signos habituales), sin ajuste
  de línea (cada salto de línea es una línea); los caracteres que no caben se rechazan diciendo
  cuáles. Helvetica no se incrusta: un PDF/A deja de serlo; en un PDF etiquetado se puede perder la
  accesibilidad de las páginas tocadas.
- Imágenes PNG o JPEG de hasta 64 MB y 40 megapíxeles cada una, y 120 megapíxeles y 200 MB entre
  todas (se respeta el giro EXIF de las fotos). Por tarea: 2000 elementos, 50 imágenes, 5000
  caracteres por texto y 200 000 puntos de dibujo.
- **Tapar y reescribir no borra** lo de debajo: pone un rectángulo opaco y texto encima, y lo tapado
  sigue en el archivo. Para eliminarlo, Redactar.
- Lo nuevo queda **debajo de las anotaciones y los campos** que ya tenga la página (aplana antes si
  uno lo tapa).
- La firma es **una imagen**, no una firma digital con certificado. La dibujada se hace con el
  ratón; la escrita usa una cursiva del sistema (Segoe Script o Lucida Handwriting). No se guardan
  para otra vez.

Límites de **Recortar**: cambia el `CropBox` (y ajusta `TrimBox`, `BleedBox` y `ArtBox`); **oculta,
no borra**: lo de fuera sigue en el archivo. En cada página elegida se conserva la misma parte en
proporción a su tamaño; mínimo 10 × 10 puntos.

**Redactar** quema en negro hasta 500 zonas y tiene dos modos:

- **Copia segura** (por defecto): **todas** las páginas pasan a ser imagen a 200 ppp (menos si una
  página es muy grande; JPEG si ocupa mucho sin pérdida). La copia no tiene texto seleccionable
  (recupéralo con «PDF con OCR»), ni enlaces, marcadores, metadatos, adjuntos, capas, comentarios ni
  formularios. Un formulario XFA dinámico se convierte en la imagen de lo que se ve (con aviso).
- **Conservar el texto**: solo pasan a imagen las páginas con zonas y las que comparten algo con
  ellas (fuentes, imágenes…); las demás conservan su texto, pero sin marcadores, metadatos,
  adjuntos, etiquetado, capas, JavaScript ni numeración propia, y sus comentarios y formularios
  quedan como dibujo. Se comprueba que lo tachado no quede en el archivo y que las páginas se vean
  igual; si no, no se entrega nada. Aun así **no hay garantía absoluta**: revisa la copia. No admite
  XFA dinámico y rechaza documentos que, abiertos sin comprimir, pasan de 768 MiB.
- Se avisa si lo tachado aparece en otras partes del documento (texto, comentarios, campos). Las
  palabras de menos de 4 caracteres solo se buscan junto con el resto de su zona.
- El nombre de la copia sale del original (`informe-redactado.pdf`): si el nombre dice algo que
  tachas, renómbrala. Una copia cifrada conserva el primer elemento del `/ID` del original (qpdf no
  deja cambiarlo), lo que permite relacionarla con él.
- Una página que no cabe como imagen ni a 100 ppp (40 megapíxeles) se rechaza.

Límites de **Rellenar formularios**:

- Campos de texto (también multilínea), casillas, botones de opción y listas (desplegables,
  editables y de varias opciones). **No se listan** los de firma, los botones de acción, los de
  contraseña ni los de archivo; los de solo lectura se muestran sin poder cambiarse. Hasta 5000
  campos y 32 000 caracteres por valor.
- No se ejecuta JavaScript: los formatos y los cálculos del formulario no se aplican (de los
  campos calculados se avisa). La parte XFA de un formulario híbrido se quita de la copia; un XFA
  dinámico se rechaza.
- El texto que no cabe en un campo de una línea se guarda entero pero se ve cortado (con aviso); si
  vas a aplanar, se rechaza.
- Los caracteres que la fuente del campo no tiene se dibujan con fuentes del sistema sin incrustar
  (pueden verse distintos en otro equipo); si un carácter no se puede dibujar, se rechaza. El texto
  árabe o índico puede verse con las letras sin unir (con aviso).
- «Aplanar al guardar» funde los campos con la página: dejan de poder cambiarse.

Límites de **Anotar**:

- Resaltar, subrayar y tachar (se ajustan a las palabras de la zona; sin texto, marcan la zona),
  rectángulo, elipse, línea, flecha, mano alzada y nota. Llevan apariencia propia, **sin autor ni
  fecha**, y un `/NM` al azar. Hasta 500 nuevas y 2000 quitadas por tarea.
- Quitar una anotación se lleva su nota emergente y sus respuestas ocultas; las respuestas visibles
  quedan como comentarios sueltos (con aviso). Una anotación compartida por varias páginas se quita
  de todas.
- Las anotaciones **no ocultan nada**: lo de debajo sigue ahí. No quedan etiquetadas para la
  accesibilidad. Subrayar y tachar van como en texto horizontal.

## PDF/A y firma digital

Dos herramientas más en Inicio: «PDF a PDF/A» (en «Convertir») y «Firmar con certificado» (en
«Firmar y seguridad»). Como las demás: un PDF por tarea, el original no cambia, la copia va junto a
él (o a la carpeta que elijas) sin sobrescribir nada, y con un error o al cancelar no queda ningún
archivo. Las dos rechazan PDF de más de 512 MiB.

| Herramienta | Qué hace | Salida |
|---|---|---|
| PDF a PDF/A | guarda una copia en PDF/A-2b (fuentes incrustadas, perfil de color, XMP) y la comprueba antes de entregarla | `-pdfa.pdf` |
| Firmar con certificado | firma una copia con tu certificado `.pfx` o `.p12` (PAdES B-B), con recuadro visible o invisible | `-firmado-digital.pdf` |

Límites de **PDF a PDF/A**:

- Solo **PDF/A-2b**. Un original que ya decía ser PDF/A de otra parte o nivel sale como 2b (con aviso).
- Se quita lo que PDF/A no admite (JavaScript, acciones automáticas o que abren programas,
  multimedia, adjuntos que no son PDF/A, la parte XFA de un formulario híbrido, anotaciones no
  permitidas) y los metadatos XMP se rehacen desde las propiedades del documento; la pantalla dice
  qué cambió.
- Las fuentes que no vienen incrustadas se incrustan desde el equipo: las 14 estándar con las de
  medidas compatibles (Arial/Times/Courier de Windows o Liberation), el resto con la del mismo nombre
  si su licencia (`fsType`) lo permite.
- La comprobación es de **mundo cerrado**: lo que no sabe comprobar, lo rechaza diciendo por qué, en
  vez de entregar un PDF que diga ser PDF/A sin serlo. Se rechazan, entre otros: fuentes incrustadas
  **Type 1 o CFF** (PDF de LaTeX, OpenType CFF), CMaps con nombre, imágenes en línea comprimidas,
  fuentes que no están en el equipo o no permiten incrustarse, color **CMYK sin perfil de
  impresión**, imágenes JPEG 2000, PostScript, formularios XFA dinámicos, carteras de PDF, y los PDF
  **cifrados** (quítale antes la contraseña con «Desbloquear») o **firmados** (convierte primero y
  firma la copia PDF/A).
- Cualquier otra herramienta que cambie después la copia (recortar, numerar, comprimir, organizar,
  editar…) **le quita la marca PDF/A** y lo avisa: la copia ya no lo cumple. Firmar con certificado
  sí la conserva.

Límites de **Firmar con certificado**:

- Firma **PAdES B-B** (SHA-256, atributo `signing-certificate-v2`; claves RSA de 2048 bits o más y
  ECDSA P-256/P-384). Se añade al final del archivo (actualización incremental): el contenido y las
  firmas anteriores no se tocan, y un PDF ya firmado se puede volver a firmar.
- **Sin sello de tiempo ni comprobación de revocación** (necesitarían internet): la hora es la del
  equipo y un lector puede no dar la firma por verificada a largo plazo. Con un certificado que no es
  de una autoridad de confianza (p. ej. uno creado por ti), el lector muestra «identidad no
  verificada»: la firma es correcta, pero no sabe de quién es.
- El certificado **no se instala** en ningún almacén de Windows ni se copia: se importa en memoria,
  sin guardar la clave, y se libera al terminar. La contraseña no se guarda ni va a los registros.
  Se avisa si el certificado ha caducado, aún no es válido o no está pensado para firmar documentos;
  uno cuyo uso de clave no incluye la firma digital se rechaza. `.pfx` de hasta 1 MiB.
- El recuadro visible lleva el nombre del firmante y la fecha (y, si quieres, la imagen de firma de
  «Firmar»), con motivo y lugar opcionales de hasta 300 caracteres. En un PDF/A el recuadro se dibuja
  en el espacio de color de su perfil (gris o CMYK si no es RGB; sin transparencia en PDF/A-1), así
  que sus colores pueden cambiar algo de tono.
- No se firman PDF **cifrados** ni **certificados** (con DocMDP: otra firma invalidaría la
  certificación). Un PDF con la tabla de referencias rota o datos antes de `%PDF` se rechaza (guárdalo
  antes con Comprimir u Organizar). Algunos PDF guardados con Word (índice híbrido) son válidos, pero
  ciertos validadores estrictos los rechazan: se avisa.
- **Firma lo último**: cualquier cambio posterior con otra herramienta invalida la firma (la app lo
  avisa en esa herramienta).

## OCR (leer PDF escaneados)

El OCR usa Tesseract 5.5.4, incluido en la app, como proceso aparte. Todo ocurre en tu equipo: no hay
ninguna descarga ni conexión.

- **PDF con OCR** (en Inicio): convierte un PDF escaneado en uno en el que se puede buscar y
  seleccionar texto. Solo se leen las páginas sin texto útil; las demás y las imágenes originales
  quedan como estaban (sin recomprimir). El original no se modifica.
- **Usar OCR** (en «Desde PDF»): el texto leído alimenta las conversiones a Word, Excel y PowerPoint.
  Se activa solo cuando el PDF tiene páginas sin texto. En PowerPoint, el fondo de una página
  escaneada es su imagen con las palabras tapadas y el texto en cuadros editables.
- **Idiomas:** vienen español e inglés (más el modelo de orientación); por defecto se usan los dos y
  se pueden elegir hasta 3 a la vez. Los escaneos girados 90°, 180° o 270° se enderezan solos.
- **Otros 15 idiomas** (danés, alemán, francés, italiano, japonés, coreano, neerlandés, polaco,
  portugués, ruso, sueco, turco, noruego, chino simplificado y tradicional): descarga tú el archivo
  `<código>.traineddata` (p. ej. `deu.traineddata`) de
  [tessdata_fast](https://github.com/tesseract-ocr/tessdata_fast) y elígelo en Ajustes → «Idiomas de
  OCR» → «Añadir idioma…». La app no descarga nada; comprueba que el modelo carga y guarda una copia
  en `%APPDATA%\com.seraphin.pdf\tessdata`.

Límites:

- Un **PDF protegido** (con contraseña de apertura o solo de permisos) no admite OCR: quítasela
  primero con «Desbloquear». La conversión sin OCR sigue funcionando con su contraseña.
- En la copia con OCR, una **firma digital** deja de ser válida (la app lo avisa). Algunos PDF dañados
  o que no se puedan reescribir sin cambiar su aspecto se rechazan.
- **Tablas:** en páginas escaneadas solo se detectan por la alineación del texto; no se leen las líneas
  dibujadas dentro de la foto.
- No se reconocen **negrita, cursiva ni color** del texto escaneado, ni la **escritura vertical**
  (japonés y chino), ni se endereza una inclinación leve.
- La precisión depende del escaneo: en las páginas de prueba renderizadas, la mayoría supera el 98 %
  de las palabras, pero los índices con puntos guía y las tablas densas de letra pequeña bajan mucho.
  Revisa el resultado.
- Una página muy grande se lee a menos resolución (tope de 25 megapíxeles); cada página tarda unos
  segundos.

## Publicar

`.github/workflows/release.yml` se ejecuta al empujar una etiqueta `v*` (p. ej. `v1.0.0`):

1. Comprueba que `Cargo.toml`, `app/package.json`, `app/src-tauri/tauri.conf.json` y `Cargo.lock`
   tienen la misma versión que la etiqueta.
2. Prepara los motores con `vendor.yml` (incluido LibreOffice), compila el instalador NSIS, lo instala
   en silencio y prueba la copia de LibreOffice instalada.
3. Calcula `SHA256SUMS.txt` y crea la publicación como **borrador**.
4. Antes de publicar manualmente, comprueba que los únicos adjuntos sean el instalador
   `Seraphin-PDF_<versión>_x64-setup.exe` y `SHA256SUMS.txt`, y que la huella coincida.
   Conserva los videos, las galerías y los archivos de prueba fuera de la publicación.

Con «Run workflow» (`workflow_dispatch`) hace un ensayo: compila, prueba y deja el instalador como
artefacto del run, sin crear release.

## Licencias

- Seraphin PDF se distribuye bajo **GPL-3.0-or-later** (ver [`LICENSE`](LICENSE)). El código fuente
  de cada versión está en este repositorio, en la etiqueta correspondiente (p. ej. `v1.0.0`).
- Los componentes de terceros (bibliotecas de Rust y JavaScript, PDFium, libheif/libde265,
  LibreOffice, qpdf, Tesseract y sus modelos) conservan sus licencias (ver
  [`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md), que también va dentro del instalador, en
  `licenses/`, junto a los textos de licencia de cada motor). Se regenera con `scripts/licenses.ps1`
  (requiere `cargo-about`).
- Reglas del proyecto en [`AGENTS.md`](AGENTS.md).

<p align="center"><em>Create by Kjsvbshk</em></p>
