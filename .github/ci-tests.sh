#!/usr/bin/env bash
# Pruebas Rust que CI ejecuta mientras no descarga los motores (PDFium, qpdf, Tesseract,
# libheif, LibreOffice: llegan con las tareas 3 y 5 de la Fase 9).
#
# Criterio: un binario de pruebas entra si pasa sin `vendor/` (las pruebas que dependen de un
# motor opcional se saltan con `SKIP`). Los que cargan PDFium sin alternativa (`test_service`,
# `PdfHandle`) quedan fuera hasta que CI tenga los motores; no se tocan pruebas para que pasen.
# Las pruebas de Windows (Job Objects, CNG, Office, WebView2) están marcadas con `cfg(windows)`
# y en macOS compilan a binarios vacíos.
set -o pipefail

failed=()

# run <argumentos de cargo test> [-- <argumentos del binario de pruebas>]
# Sigue con el resto aunque falle uno: así un run de CI enseña todos los fallos.
run() {
  local cargo_args=() test_args=() seen=0
  for a in "$@"; do
    if [ "$seen" = 0 ] && [ "$a" = "--" ]; then seen=1; continue; fi
    if [ "$seen" = 0 ]; then cargo_args+=("$a"); else test_args+=("$a"); fi
  done
  echo "::group::cargo test ${cargo_args[*]}"
  if ! cargo test "${cargo_args[@]}" -- --test-threads=2 "${test_args[@]}"; then
    failed+=("${cargo_args[*]}")
  fi
  echo "::endgroup::"
}

# Núcleo sin motores.
run -p sp-core
run -p sp-examples
run -p sp-sign

# Conversión: registro, ejecutor, formatos, ZIP y EPUB con motores falsos. Fuera, la prueba
# unitaria del motor OCR que renderiza con PDFium.
run -p sp-convert --lib --test format --test registry --test registry_modes --test runner \
  --test zip --test epub --test webview_engine \
  -- --skip engines::ocr::tests::a_copy_that_lost_a_drawing_is_caught_by_the_render

# Reflujo y OOXML: lógica pura (las pruebas con PDF real necesitan PDFium).
run -p sp-reflow --lib --test order --test values
run -p sp-ooxml --lib

# LibreOffice/Office: detección, perfil y sondeos con procesos señuelo.
run -p sp-office --lib --test locate_profile --test license --test msoffice_probe

# OCR: modelos, contrato de Tesseract y PDF sintético (sin Tesseract se salta).
run -p sp-ocr --lib --test synth --test run

# qpdf: sin `vendor/qpdf` sus pruebas se saltan.
run -p sp-organize --lib --test qpdf

# App: contratos IPC, configuración y seguridad (capabilities, CSP), rutas y argumentos.
run -p seraphin-pdf-app --test args --test capabilities --test config --test events \
  --test signature_commands --test thumbnail --test organize_commands --test paths

if [ "${#failed[@]}" -gt 0 ]; then
  printf 'Fallaron: %s\n' "${failed[@]}"
  exit 1
fi
