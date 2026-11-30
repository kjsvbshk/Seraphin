# Fixtures de prueba

- `protegido-123.pdf`: 1 pagina en blanco (A4), cifrado AES-256, contrasena de apertura `123`
  (propietario `123`). Generado con `pypdf` (BSD) en un venv aislado (no hay `qpdf`):

  ```python
  from pypdf import PdfWriter
  w = PdfWriter()
  w.add_blank_page(width=595, height=842)
  w.encrypt(user_password="123", owner_password="123", algorithm="AES-256")
  w.write(open("protegido-123.pdf", "wb"))
  ```
  (`pip install pypdf cryptography`.)
- `solo-propietario.pdf` (Fase 4, Tarea 6): una pagina A4 con una linea de texto, cifrada AES-128 **solo con
  contrasena de propietario** (`dueno`): se abre sin pedir contrasena. Para probar que el OCR rechaza cualquier
  PDF cifrado. Generado con `pypdf` (BSD): `add_blank_page`, un content stream `BT /F1 12 Tf 72 700 Td
  (Documento con permisos restringidos) Tj ET` con Helvetica y
  `encrypt(user_password="", owner_password="dueno", algorithm="AES-128")`.
- `no-es-pdf.pdf`: texto plano con extension `.pdf`, para probar `CorruptPdf`.
- `escaneado.pdf` (Fase 3, Tarea 5): una pagina con la imagen `img/horizontal.png` y **sin texto**
  (simula un escaneo; PDF → Office debe dar `NoText`). Generado con el propio `images_to_pdf` de
  sp-pdf (PDFium, opciones por defecto):
  `cargo run -p sp-pdf --example gen_fixtures -- --escaneado tests/fixtures/img/horizontal.png tests/fixtures/escaneado.pdf`
  (no sobrescribe: borra el anterior antes de regenerarlo).

Los PDF reales de prueba no se versionan (contienen datos de personas): cada equipo los tiene en
`docs/examples/` (ignorada por git; solo lectura) o en la carpeta de `SP_EXAMPLES_DIR`, con un
manifiesto local `manifest.toml` que asigna cada papel (`spreadsheet`, `presentation`, `thesis`,
`manual`, `cv1`, `cv2`) a su archivo. Las pruebas los piden por papel (`crates/sp-examples`); si
faltan, se saltan con un aviso `SKIP`, y con `SP_REQUIRE_EXAMPLES=1` la falta es un fallo.

Escaneos para el OCR (Fase 4): no hay fixtures nuevos. Las pruebas los generan al vuelo renderizando
paginas de los ejemplos locales (rectas, giradas o metidas en un PDF de una imagen) en carpetas temporales.

## `img/` (Tarea 6)

Imagenes pequenas y deterministas, generadas con `cargo run -p sp-pdf --example gen_fixtures -- tests/fixtures/img`
(codigo en `crates/sp-pdf/examples/gen_fixtures.rs`; usa `image`, `tiff`, MIT/Apache):

- `vertical.jpg`: JPEG 200x120 almacenado apaisado con EXIF `Orientation = 6` (APP1 escrito a mano), asi que se ve 120x200.
- `horizontal.png`: 160x100. `plano.bmp`: 90x90. `foto.webp`: 128x96 (lossless).
- `anim.gif`: 64x48, 2 fotogramas (rojo y azul).
- `multi.tif`: TIFF de 2 fotogramas RGB (100x60 y 60x100).

## `img/iphone.heic` (Tarea 6b)

HEIC sintetico de 200x120 (degradado + tablero, esquina blanca de 40x40) con `irot` de 90 grados, asi que
la foto visible es 120x200 (vertical). Sin material de terceros: lo genero el autor y se publica como CC0.
Codificado con libheif 1.23.7 + kvazaar (BSD-3-Clause) en una instalacion vcpkg aparte y desechable
(`libheif[core,libde265,kvazaar]`; **nunca x265/GPL**), con un programa C de ~40 lineas:
`heif_image_create` RGB 8 bit con el patron, `heif_context_get_encoder_for_format(HEVC)`,
`heif_encoder_set_lossy_quality(90)`, `encoding_options->image_orientation = heif_orientation_rotate_90_cw`
(libheif lo escribe como `irot`), `heif_context_write_to_file`. Los tests de `sp-convert` necesitan
`vendor/libheif/bin/` (`scripts/fetch-vendor.ps1 -VcpkgRoot <vcpkg>`).

## `office/` (Fase 2, Tarea 1)

Documentos de prueba de `sp-office` (`crates/sp-office/tests/`). Todos contienen el texto
`Seraphin prueba <ext>` (p. ej. `muestra.docx` -> `Seraphin prueba docx`). Se generaron con el
LibreOffice 26.8.3 extraido por `scripts/fetch-libreoffice.ps1` (en `vendor/libreoffice`), en modo
`--headless` con un perfil desechable (`-env:UserInstallation=file:///<tmp>/prof`), desde fuentes de
texto escritas a mano. Sin material de terceros.

- `muestra.txt`, `muestra.html`, `muestra.rtf`, `muestra.csv`, `muestra.tsv`: escritos a mano
  (el RTF es `{\rtf1\ansi\deff0 {\fonttbl{\f0 Arial;}}\f0\fs24 Seraphin prueba rtf\par}`).
- `muestra.doc` / `.docx` / `.odt`: `soffice --convert-to "doc:MS Word 97" | "docx:MS Word 2007 XML" | odt`
  sobre un `.txt` con el texto de la muestra.
- `muestra.xls` / `.xlsx` / `.ods`: `--convert-to "xls:MS Excel 97" | "xlsx:Calc MS Excel 2007 XML" | ods`
  sobre un `.csv` de una sola celda.
- `muestra.ppt` / `.pptx` / `.odp`: `--convert-to "ppt:MS PowerPoint 97" | "pptx:Impress MS PowerPoint 2007 XML" | odp`
  sobre un `.fodp` (ODF plano) minimo con una diapositiva y un cuadro de texto.
- `punto-y-coma.csv` (UTF-8) y `ansi-punto-y-coma.csv` (Windows-1252): `Año;Señal` / `2024;10`, para probar la
  deteccion de separador y de juego de caracteres.
- `protegido.docx`: `muestra.docx` cifrado con contrasena `123` con `msoffcrypto-tool` 6.1 (MIT) en un venv
  aislado (`pip install msoffcrypto-tool`):

  ```python
  import msoffcrypto
  with open("muestra.docx", "rb") as f, open("protegido.docx", "wb") as out:
      msoffcrypto.OfficeFile(f).encrypt("123", out)
  ```
- `danado.docx`: los primeros 300 bytes de `muestra.docx` (ZIP truncado, sin directorio central).
- `muestra.pages`: **sintetico** (ZIP con `QuickLook/Preview.pdf` generado desde un `.txt`, `QuickLook/Thumbnail.jpg`
  minimo e `Index.zip` vacio). LibreOffice no puede importarlo (no es un Pages real); solo prueba que el motor falla
  con un error normal y sin colgarse.
- No hay fixture `.hwp`: ningun generador de licencia permitida (pyhwp es AGPL; LibreOffice no exporta HWP).

## `ospp/` (salida de `OSPP.VBS /dstatus`, motor Microsoft Office)

- `grace-expired.txt`: **real**, capturada el 2026-11-28 en este equipo (Microsoft 365 v16.0.20625)
  con `cscript //nologo "C:\Program Files\Microsoft Office\root\Office16\OSPP.VBS" /dstatus`
  (stdin nulo, ~13 s; redirigida a archivo con `Start-Process -RedirectStandardOutput`). Dos productos
  `---NOTIFICATIONS---` con `0xC004F009` (periodo de gracia caducado: `O365ProPlusR_Grace`,
  `O365HomePremR_Grace`) y `Office16OneNoteFreeR_Bypass` `---LICENSED---`.
- `licensed.txt`: **derivado**: el estado del bloque `O365ProPlusR_Grace` cambiado de `---NOTIFICATIONS---`
  a `---LICENSED---` (el resto igual).
- `onenote-only.txt`: **derivado**: solo la cabecera, el bloque de OneNote Free y el pie.

## `img/cmyk-adobe.jpg`, `img/paleta-transparente.png` (marca de agua, `sp-docops`)

- Generados el 2026-11-29 con Pillow 11.3 (solo herramienta; no es dependencia del proyecto), 40x20:
  ```python
  from PIL import Image
  im = Image.new("CMYK", (40, 20))   # izquierda cian (255,0,0,0), derecha amarillo (0,0,255,0)
  ...; im.save("cmyk-adobe.jpg", quality=95)          # JPEG de 4 componentes con Adobe APP14
  im = Image.new("P", (40, 20))      # indice 0 = rojo opaco (izquierda), 1 = verde transparente (derecha)
  im.putpalette([255,0,0, 0,255,0] + [0]*750)
  ...; im.save("paleta-transparente.png", transparency=bytes([255, 0]))   # PNG con paleta y tRNS
  ```

## `pdfa/` (Fase 8, Tarea 1)

PDF/A hechos por otro programa, para comprobar que convertirlos no los empeora. Sin material de
terceros (texto escrito a mano).

- `externo-2b.pdf`: `externo.html` (un título y una línea con acentos, comillas y `€`) exportado
  con el LibreOffice de `vendor/libreoffice`, en `--headless` con perfil desechable:
  `soffice --convert-to 'pdf:writer_pdf_Export:{"SelectPdfVersion":{"type":"long","value":"2"}}'`.
  veraPDF 1.28.2: válido como PDF/A-2b.
- `externo-2u.pdf`: el mismo archivo con `<pdfaid:conformance>B` cambiado por `U` (mismos bytes de
  largo, así que el resto no cambia). veraPDF 1.28.2: válido como PDF/A-2u.
- `edge.pdf`: `pagina.html` (título, una línea con acentos, comillas y `€`, y una lista) impreso con
  Microsoft Edge 158 en `--headless --print-to-pdf --no-pdf-header-footer` y perfil desechable
  (Skia/PDF; lleva `/Type /ParentTree`, que ISO 32000-1 no define). No es PDF/A.

## `sign/` (Fase 8, Tarea 2)

Certificados `.pfx` de prueba de `sp-sign` (`crates/sp-sign/tests/`). **Solo pruebas**: identidades
ficticias (`O = Seraphin Pruebas`), claves generadas para esto y que solo existen dentro de los `.pfx`.
Se regeneran con `bash tests/fixtures/sign/generate.sh` (Git Bash; usa el `openssl` que trae Git for
Windows, o el de la variable `OPENSSL`). RSA/EC son aleatorios: se obtiene algo equivalente (mismos
nombres, fechas, usos de clave y contraseñas), no los mismos bytes. Los PEM intermedios viven en una
carpeta temporal que se borra al terminar.

Contraseña de todos: `Seraphin-prueba-1`, salvo `acentos.pfx` (`contraseña-Ñandú-áé`) y `vacia.pfx`
(vacía). Validez 2026-01-01 a 2046-01-01 salvo donde se indica. Uso de clave
`digitalSignature, nonRepudiation` salvo donde se indica. PKCS#12 por defecto de OpenSSL 3
(AES-256-CBC + PBKDF2, MAC SHA-256) salvo `legado-3des.pfx`.

- `rsa2048.pfx`, `rsa4096.pfx`: autofirmados RSA (CN `Prueba Seraphin RSA 2048` / `4096`).
- `ec-p256.pfx`, `ec-p384.pfx`: autofirmados ECDSA P-256 / P-384.
- `acentos.pfx`: contraseña y CN (`Firmante de Prueba Ñandú`) con acentos.
- `vacia.pfx`: contraseña vacía.
- `legado-3des.pfx`: cifrado `PBE-SHA1-3DES` y MAC SHA-1, como los que exporta Windows.
- `caducado.pfx` (2020-01-01 a 2021-01-01), `futuro.pfx` (2044-01-01 a 2046-01-01).
- `sin-uso-firma.pfx`: uso de clave solo `keyEncipherment` (se rechaza para firmar).
- `sin-clave.pfx`: el certificado de `rsa2048` sin clave privada (`-nokeys`).
- `cadena.pfx`: firmante RSA emitido por una intermedia ECDSA P-256, emitida por una raíz RSA; el
  `.pfx` lleva los tres (la firma incluye firmante e intermedia, no la raíz).
- `eku-servidor.pfx`: ECDSA P-256 con EKU solo `serverAuth` (se abre con aviso de propósito).
- `eku-documentos.pfx`: ECDSA P-256 con EKU `documentSigning` (1.3.6.1.5.5.7.3.36), sin aviso.
- `cadena-renovada.pfx`: dos intermedias con el **mismo nombre** y claves distintas (la vieja va
  primero en el `.pfx`); el firmante lo emite la nueva. Solo AKI/SKI elige la buena.
- `certs/*.der`: certificados públicos sueltos (sin claves) de la raíz, intermedias y firmantes de
  arriba (`raiz`, `inter`, `hoja`, `nosign`, `intervieja`, `internueva`, `hojarenovada`) para las
  pruebas unitarias de selección del firmante y de la cadena.

Regenerados todos el 2026-11-29 al añadir los tres últimos (las claves cambian en cada ejecución).
