#!/usr/bin/env bash
# BORRADOR SIN PROBAR (nunca ejecutado en un Mac ni en CI): ver plan Fase 9, macOS aplazado.
# Prepara vendor/ (y vendor-dev/) en macOS Apple Silicon con las mismas versiones que Windows:
#   - vendor/pdfium/     PDFium (bblanchon/pdfium-binaries, tag + SHA-256 fijados)        [aqui]
#   - vendor/libheif/    libheif + libde265 (LGPL, dylib aparte)    [fetch-libheif.sh, vcpkg]
#   - vendor/qpdf/       qpdf compilado del tarball fijado          [fetch-qpdf.sh, vcpkg]
#   - vendor/tesseract/  Tesseract + modelos                        [fetch-tesseract.sh, vcpkg]
#   - vendor/libreoffice/LibreOffice.app                            [fetch-libreoffice.sh]
#   - vendor-dev/verapdf/ veraPDF, solo pruebas                     [fetch-verapdf.sh, Java]
#
# Uso:
#   scripts/mac/fetch-vendor.sh --vcpkg-root <checkout de vcpkg> [--skip-pdfium] [--skip-libheif]
#       [--skip-qpdf] [--skip-tesseract] [--skip-libreoffice] [--skip-verapdf]
#   (o VCPKG_ROOT en el entorno; sin vcpkg se omiten libheif, qpdf y Tesseract, como en Windows)
#
# --vcpkg-root debe ser un checkout de https://github.com/microsoft/vcpkg en el commit fijado en
# common.sh (el mismo que Windows). Cada parte deja un sello (.tag-macos / .build-macos /
# .version-macos) y no se rehace si ya esta con la misma version. Los sellos de Windows (.tag,
# .build, .version) son otros archivos: vendor/ se prepara en cada sistema por separado.
#
# El tag de PDFium debe corresponder a la feature `pdfium_NNNN` de pdfium-render
# (crates/sp-pdf/Cargo.toml) y es el mismo que en scripts/fetch-vendor.ps1.
#
# Solo se usa al preparar vendor/: la aplicacion no descarga nada.
set -euo pipefail
# shellcheck source=scripts/mac/common.sh
source "$(dirname "$0")/common.sh"

PDFIUM_TAG='chromium/8125'
PDFIUM_SHA256='4939bd935ac83ddc09a3a4f038bc43a19cea1660316a3667f26cb07a070e139d' # pdfium-mac-arm64.tgz

usage() { sed -n '3,24p' "$0" >&2; }

vcpkg_root="${VCPKG_ROOT:-}"
skip_pdfium=0 skip_libheif=0 skip_qpdf=0 skip_tesseract=0 skip_libreoffice=0 skip_verapdf=0
while [ $# -gt 0 ]; do
    case "$1" in
    --vcpkg-root)
        [ $# -ge 2 ] || die '--vcpkg-root necesita una ruta'
        vcpkg_root="$2"
        shift
        ;;
    --skip-pdfium) skip_pdfium=1 ;;
    --skip-libheif) skip_libheif=1 ;;
    --skip-qpdf) skip_qpdf=1 ;;
    --skip-tesseract) skip_tesseract=1 ;;
    --skip-libreoffice) skip_libreoffice=1 ;;
    --skip-verapdf) skip_verapdf=1 ;;
    -h | --help)
        usage
        exit 0
        ;;
    *)
        usage
        die "opcion desconocida: $1"
        ;;
    esac
    shift
done

require_macos_arm64

install_pdfium() {
    local dest="$ROOT/vendor/pdfium" want tmp out
    local dylib="$dest/bin/libpdfium.dylib" stamp="$dest/.tag-macos"
    want="$PDFIUM_TAG $PDFIUM_SHA256"
    if [ -f "$dylib" ] && stamp_is "$stamp" "$want"; then
        log "PDFium $PDFIUM_TAG ya esta en $dest"
        return
    fi
    tmp="$(new_tmp pdfium)"
    fetch_verified \
        "https://github.com/bblanchon/pdfium-binaries/releases/download/${PDFIUM_TAG//\//%2F}/pdfium-mac-arm64.tgz" \
        "$tmp/pdfium.tgz" "$PDFIUM_SHA256"
    out="$tmp/x"
    mkdir -p "$out"
    tar -xzf "$tmp/pdfium.tgz" -C "$out"
    [ -f "$out/lib/libpdfium.dylib" ] || die 'el paquete de PDFium no trae lib/libpdfium.dylib'
    ensure_signed "$out/lib/libpdfium.dylib"
    assert_macho "$out/lib/libpdfium.dylib"

    mkdir -p "$dest"
    # Sin sello hasta terminar: un fallo a medias no debe quedar como "ya esta".
    rm -f "$stamp"
    reset_dirs "$dest" bin licenses
    cp "$out/lib/libpdfium.dylib" "$dest/bin/"
    cp -R "$out/licenses/." "$dest/licenses/"
    cp "$out/LICENSE" "$out/VERSION" "$dest/"
    printf '%s' "$want" >"$stamp"
    log "PDFium $PDFIUM_TAG instalado en $dest"
}

here="$(dirname "$0")"
with_vcpkg=()
[ -n "$vcpkg_root" ] && with_vcpkg=(--vcpkg-root "$vcpkg_root")

[ "$skip_pdfium" = 1 ] || install_pdfium
for part in libheif qpdf tesseract; do
    skip_var="skip_$part"
    [ "${!skip_var}" = 1 ] && continue
    if [ -z "$vcpkg_root" ]; then
        log "$part: omitido (indica --vcpkg-root <checkout de vcpkg> para compilarlo)"
        continue
    fi
    bash "$here/fetch-$part.sh" ${with_vcpkg[@]+"${with_vcpkg[@]}"}
done
[ "$skip_libreoffice" = 1 ] || bash "$here/fetch-libreoffice.sh"
[ "$skip_verapdf" = 1 ] || bash "$here/fetch-verapdf.sh"
log 'vendor/ listo'
