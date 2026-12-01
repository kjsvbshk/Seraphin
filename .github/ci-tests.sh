#!/usr/bin/env bash
# Pruebas Rust que CI ejecuta mientras no descarga los motores (PDFium, qpdf, Tesseract,
# libheif, LibreOffice: llegan con las tareas 3 y 5 de la Fase 9).
#
# Criterio: un binario de pruebas entra si pasa sin `vendor/` (las pruebas que dependen de un
# motor opcional se saltan con `SKIP`). Los que cargan PDFium sin alternativa (`test_service`,
# `PdfHandle`) quedan fuera hasta que CI tenga los motores; no se tocan pruebas para que pasen.
# Las pruebas de Windows (Job Objects, CNG, Office, WebView2) están marcadas con `cfg(windows)`
# y en macOS compilan a binarios vacíos; las de la capa Unix (`cfg(unix)`, algunas solo macOS),
# al revés. Lo que en macOS depende de la impresora HTML (tarea 6) se indica en su caso.
set -o pipefail

failed=()
mac=0
[ "$(uname -s)" = Darwin ] && mac=1

# run <argumentos de cargo test> [-- <argumentos del binario de pruebas>]
# Sigue con el resto aunque falle uno: así un run de CI enseña todos los fallos.
run() {
  local cargo_args=() test_args=() seen=0
  for a in "$@"; do
    if [ "$seen" = 0 ] && [ "$a" = "--" ]; then seen=1; continue; fi
    if [ "$seen" = 0 ]; then cargo_args+=("$a"); else test_args+=("$a"); fi
  done
  echo "::group::cargo test ${cargo_args[*]}"
  if ! cargo test --no-fail-fast "${cargo_args[@]}" -- --test-threads=2 "${test_args[@]}"; then
    failed+=("${cargo_args[*]}")
  fi
  echo "::endgroup::"
}

# Núcleo sin motores. Incluye la capa Unix (`process_unix`: grupos de procesos, vigilante de
# memoria y barrido de huérfanos en macOS) y la de Windows (`process`: Job Objects).
run -p sp-core
run -p sp-examples
run -p sp-sign

# Conversión: registro, ejecutor, formatos, ZIP y EPUB con motores falsos. Fuera, la prueba
# unitaria del motor OCR que renderiza con PDFium. El motor HTML (`webview_engine`) solo se
# registra en Windows: en macOS su regla de carpeta amplia (`is_broad_folder`) es de la tarea 6.
convert=(--lib --test format --test registry --test registry_modes --test runner --test zip --test epub)
[ "$mac" = 0 ] && convert+=(--test webview_engine)
run -p sp-convert "${convert[@]}" \
  -- --skip engines::ocr::tests::a_copy_that_lost_a_drawing_is_caught_by_the_render

# Reflujo y OOXML: lógica pura (las pruebas con PDF real necesitan PDFium).
run -p sp-reflow --lib --test order --test values
run -p sp-ooxml --lib

# LibreOffice/Office: detección, perfil y sondeos con procesos señuelo.
run -p sp-office --lib --test locate_profile --test license --test msoffice_probe

# OCR: modelos, contrato de Tesseract y PDF sintético (sin Tesseract se salta).
run -p sp-ocr --lib --test synth --test run

# Documento: solo las pruebas de fuentes de PDF/A (lectura y subconjunto de Arial del sistema,
# `C:\Windows\Fonts` o `/System/Library/Fonts/Supplemental`). El resto de `sp-docops --lib` usa
# PDFium/qpdf y entra cuando CI tenga los motores (tareas 3–5).
run -p sp-docops --lib -- pdfa::fonts::

# qpdf: sin `vendor/qpdf` sus pruebas se saltan.
run -p sp-organize --lib --test qpdf

# App: contratos IPC, configuración y seguridad (capabilities, CSP), rutas y argumentos. Fuera
# la prueba que exige la copia de PDFium de `vendor/`.
run -p seraphin-pdf-app --test capabilities --test config --test events --test signature_commands \
  --test organize_commands --test args --test paths --test thumbnail \
  -- --skip vendor_dir_prefers_packaged_resources

if [ "${#failed[@]}" -gt 0 ]; then
  printf 'Fallaron: %s\n' "${failed[@]}"
  exit 1
fi
