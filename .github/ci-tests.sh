#!/usr/bin/env bash
# Pruebas Rust que CI ejecuta mientras no descarga los motores (PDFium, qpdf, Tesseract,
# libheif, LibreOffice: llegan con las tareas 3 y 5 de la Fase 9).
#
# Criterio: un binario de pruebas entra si pasa sin `vendor/` (las pruebas que dependen de un
# motor opcional se saltan con `SKIP`). Los que cargan PDFium sin alternativa (`test_service`,
# `PdfHandle`) quedan fuera hasta que CI tenga los motores; no se tocan pruebas para que pasen.
# Las pruebas de Windows (Job Objects, CNG, Office, WebView2) están marcadas con `cfg(windows)`
# y en macOS compilan a binarios vacíos. Lo que en macOS depende de la capa Unix (tarea 2) o
# de la impresora HTML (tarea 6) se indica en cada caso.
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

# Núcleo sin motores. En macOS, `process_alive` para Unix llega con la tarea 2 (hoy siempre
# responde «vivo» fuera de Windows).
core_skip=()
[ "$mac" = 1 ] && core_skip=(--skip process_alive_tells_running_from_finished)
run -p sp-core -- "${core_skip[@]}"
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

# qpdf: sin `vendor/qpdf` sus pruebas se saltan.
run -p sp-organize --lib --test qpdf

# App: contratos IPC, configuración y seguridad (capabilities, CSP), rutas y argumentos. Fuera
# la prueba que exige la copia de PDFium de `vendor/`. En macOS, `args` («Abrir con»), `paths`,
# `thumbnail` y las pruebas de `organize_commands` que validan rutas de entrada dependen de
# `is_local_disk_path` para Unix (hoy rechaza toda ruta fuera de Windows): tarea 2.
app=(--test capabilities --test config --test events --test signature_commands
  --test organize_commands)
skip=(--skip vendor_dir_prefers_packaged_resources)
if [ "$mac" = 0 ]; then
  app+=(--test args --test paths --test thumbnail)
else
  skip+=(--skip accepts_pdf_even_without_conversion_sources
    --skip a_bad_input_is_named_by_its_position_and_never_by_its_path
    --skip conversions_are_not_capped_by_the_organize_limit)
fi
run -p seraphin-pdf-app "${app[@]}" -- "${skip[@]}"

if [ "${#failed[@]}" -gt 0 ]; then
  printf 'Fallaron: %s\n' "${failed[@]}"
  exit 1
fi
