#!/usr/bin/env bash
# Pruebas Rust que ejecuta CI.
#
# Windows: con los motores de vendor/ (PDFium, libheif, qpdf, Tesseract) y veraPDF en vendor-dev/,
# que prepara `.github/workflows/vendor.yml`; ci.yml exporta SP_REQUIRE_QPDF/TESSERACT/VERAPDF=1,
# así que su falta es un fallo y no un salto. Fuera solo LibreOffice y Microsoft Office (no hay en
# CI): sp-office `libreoffice`, `no_network`, `bundled` y `msoffice`.
#
# macOS: los motores de mac están aplazados (v1.0.0 sale solo para Windows), así que solo corren
# los binarios que pasan sin `vendor/` (las pruebas de un motor opcional se saltan con `SKIP`); los
# que cargan PDFium sin alternativa (`test_service`, `PdfHandle`) quedan fuera. Las pruebas de
# Windows (Job Objects, CNG, Office, WebView2) están marcadas con `cfg(windows)` y en macOS
# compilan a binarios vacíos; las de la capa Unix (`cfg(unix)`), al revés. No se tocan pruebas
# para que pasen.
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
  if ! cargo test --no-fail-fast "${cargo_args[@]}" -- --test-threads=2 ${test_args[@]+"${test_args[@]}"}; then
    failed+=("${cargo_args[*]}")
  fi
  echo "::endgroup::"
}

# Núcleo. Incluye la capa Unix (`process_unix`) y la de Windows (`process`: Job Objects).
run -p sp-core
run -p sp-examples
run -p sp-sign

if [ "$mac" = 0 ]; then
  # --- Windows: todo con motores, salvo LibreOffice/Office ---
  run -p sp-pdf
  run -p sp-convert
  run -p sp-reflow
  run -p sp-ooxml
  run -p sp-office --lib --test locate_profile --test license --test msoffice_probe
  run -p sp-ocr
  run -p sp-docops
  run -p sp-organize
  run -p sp-corpus
  run -p seraphin-pdf-app
else
  # --- macOS: sin motores ---
  # Conversión: registro, ejecutor, formatos, ZIP y EPUB con motores falsos. Fuera, la prueba
  # unitaria del motor OCR que renderiza con PDFium. El motor HTML (`webview_engine`) solo se
  # registra en Windows (en macOS, `is_broad_folder` es de la tarea 6).
  run -p sp-convert --lib --test format --test registry --test registry_modes --test runner \
    --test zip --test epub \
    -- --skip engines::ocr::tests::a_copy_that_lost_a_drawing_is_caught_by_the_render
  # Reflujo y OOXML: lógica pura (las pruebas con PDF real necesitan PDFium).
  run -p sp-reflow --lib --test order --test values
  run -p sp-ooxml --lib
  # LibreOffice/Office: detección, perfil y sondeos con procesos señuelo.
  run -p sp-office --lib --test locate_profile --test license --test msoffice_probe
  # OCR: modelos, contrato de Tesseract y PDF sintético (sin Tesseract se salta).
  run -p sp-ocr --lib --test synth --test run
  # Documento: solo las pruebas de fuentes de PDF/A (subconjunto de Arial del sistema).
  run -p sp-docops --lib -- pdfa::fonts::
  # qpdf: sin `vendor/qpdf` sus pruebas se saltan.
  run -p sp-organize --lib --test qpdf
  # App: contratos IPC, configuración y seguridad, rutas y argumentos. Fuera la prueba que exige
  # la copia de PDFium de `vendor/`.
  run -p seraphin-pdf-app --test capabilities --test config --test events --test signature_commands \
    --test organize_commands --test args --test paths --test thumbnail \
    -- --skip vendor_dir_prefers_packaged_resources
fi

if [ "${#failed[@]}" -gt 0 ]; then
  printf 'Fallaron: %s\n' "${failed[@]}"
  exit 1
fi
