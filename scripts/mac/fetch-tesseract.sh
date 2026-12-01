#!/usr/bin/env bash
# BORRADOR SIN PROBAR (nunca ejecutado en un Mac ni en CI): ver plan Fase 9, macOS aplazado.
# Prepara el OCR en vendor/tesseract/ para macOS Apple Silicon, con las mismas versiones y hashes
# que Windows (scripts/fetch-tesseract.ps1):
#   - bin/tesseract   Tesseract + Leptonica, un solo ejecutable estatico     [compila con vcpkg]
#   - tessdata/       modelos tessdata_fast (eng, spa, osd) y pdf.ttf         [descarga verificada]
#   - licenses/       licencia de cada componente que viaja en el paquete
#
# Uso:
#   scripts/mac/fetch-tesseract.sh --vcpkg-root <checkout de vcpkg en el commit fijado>
#
# Mismo commit de vcpkg y mismo overlay que Windows (copia del puerto `tesseract` del commit en
# target/, con dos cambios):
#   - leptonica sin sus features por defecto (gif, openjpeg, webp);
#   - GRAPHICS_DISABLED=ON (sin ScrollView, que habla por sockets) y OPENMP_BUILD=OFF.
# Triplete propio scripts/vcpkg-triplets/arm64-osx-seraphin-static.cmake (estatico, macOS 13).
# El script falla si se instala cualquier puerto fuera de PORTS (en particular curl o libarchive),
# si hay bibliotecas dinamicas junto al ejecutable o si este carga algo que no sea del sistema
# (/usr/lib, /System).
set -euo pipefail
# shellcheck source=scripts/mac/common.sh
source "$(dirname "$0")/common.sh"

TRIPLET='arm64-osx-seraphin-static'
SPECS=("tesseract[core]:$TRIPLET" "leptonica[core]:$TRIPLET" "tiff[core]:$TRIPLET")
# Puertos que acaban enlazados en el ejecutable (exactamente estos, en orden alfabetico).
PORTS='leptonica,libjpeg-turbo,libpng,tesseract,tiff,zlib'
TESS_VERSION='5.5.4'
LEPT_VERSION='1.87.0'

TESSDATA_TAG='4.1.0'
FAST_URL="https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/$TESSDATA_TAG"
TESS_URL="https://raw.githubusercontent.com/tesseract-ocr/tesseract/$TESS_VERSION"
# url|destino|tamano|blob (SHA-1 de blob de git)|sha256: los mismos valores que Windows.
DOWNLOADS=(
    "$FAST_URL/eng.traineddata|tessdata/eng.traineddata|4113088|bbef4675053b5b468cdb477053e28b1c698ba08e|7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2"
    "$FAST_URL/spa.traineddata|tessdata/spa.traineddata|2294433|72e901f13ca52cfe34cf239a368b9ed3c0ddaf26|6f2e04d02774a18f01bed44b1111f2cd7f3ba7ac9dc4373cd3f898a40ea6b464"
    "$FAST_URL/osd.traineddata|tessdata/osd.traineddata|10562727|527457ca8f8fe1fda7c2f88bce3c0e4be12be9d0|9cf5d576fcc47564f11265841e5ca839001e7e6f38ff7f7aacf46d15a96b00ff"
    "$TESS_URL/tessdata/pdf.ttf|tessdata/pdf.ttf|572|d1472b20ef1aebbf5e11573867e9ac13873681b9|c7845420925a23d88ed830a63957b8af85a66a8daf8d9fc90e843673b2ef1a59"
    "$FAST_URL/LICENSE|licenses/tessdata_fast.txt|11358|d645695673349e3947e8e5ae42332d0ac3164cd7|cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30"
)

vcpkg_root="${VCPKG_ROOT:-}"
while [ $# -gt 0 ]; do
    case "$1" in
    --vcpkg-root)
        [ $# -ge 2 ] || die '--vcpkg-root necesita una ruta'
        vcpkg_root="$2"
        shift
        ;;
    *) die "opcion desconocida: $1" ;;
    esac
    shift
done
[ -n "$vcpkg_root" ] || die 'falta --vcpkg-root <checkout de vcpkg>'
require_macos_arm64

DEST="$ROOT/vendor/tesseract"
STAMP="$DEST/.build-macos"
sums=''
for d in "${DOWNLOADS[@]}"; do sums="$sums${sums:+,}$(printf '%s' "${d##*|}" | cut -c1-12)"; done
WANT="$VCPKG_COMMIT ${SPECS[*]} triplet=$(short_hash "$TRIPLETS_DIR/$TRIPLET.cmake") overlay=nographics,noopenmp tessdata_fast=$TESSDATA_TAG $sums"

complete=1
[ -f "$DEST/bin/tesseract" ] || complete=0
for d in "${DOWNLOADS[@]}"; do
    rest="${d#*|}"
    [ -f "$DEST/${rest%%|*}" ] || complete=0
done
if [ "$complete" = 1 ] && stamp_is "$STAMP" "$WANT"; then
    log "Tesseract ya esta en $DEST"
    exit 0
fi

vcpkg_root="$(cd "$vcpkg_root" && pwd)"
vcpkg_bootstrap "$vcpkg_root"
[ "$(port_version "$vcpkg_root" tesseract)" = "$TESS_VERSION" ] || die "el puerto tesseract no es $TESS_VERSION"
[ "$(port_version "$vcpkg_root" leptonica)" = "$LEPT_VERSION" ] || die "el puerto leptonica no es $LEPT_VERSION"

# Overlay: copia del puerto del commit fijado con los dos cambios de la cabecera.
overlay="$ROOT/target/vcpkg-tesseract-overlay-macos"
rm -rf "$overlay"
mkdir -p "$overlay/tesseract"
cp -R "$vcpkg_root/ports/tesseract/." "$overlay/tesseract/"
# edit <archivo> <expresion perl>: falla si la expresion no cambia nada (el puerto cambio).
edit() {
    local file="$overlay/tesseract/$1"
    cp "$file" "$file.orig"
    perl -0pi -e "$2" "$file"
    if cmp -s "$file" "$file.orig"; then die "El puerto tesseract cambio: no se pudo editar $1"; fi
    rm -f "$file.orig"
}
edit vcpkg.json 's/^([ \t]*)"leptonica",/$1\{ "name": "leptonica", "default-features": false \},/m'
edit portfile.cmake 's/^([ \t]*)-DUSE_SYSTEM_ICU=True/$1-DUSE_SYSTEM_ICU=True\n$1-DGRAPHICS_DISABLED=ON\n$1-DOPENMP_BUILD=OFF/m'

install_root="$ROOT/target/vcpkg-tesseract-macos"
"$vcpkg_root/vcpkg" install "${SPECS[@]}" --overlay-ports="$overlay" --overlay-triplets="$TRIPLETS_DIR" \
    --x-install-root="$install_root" --clean-buildtrees-after-build --clean-packages-after-build \
    --no-print-usage || die 'vcpkg install fallo'

ports="$(installed_ports "$vcpkg_root/vcpkg" "$install_root" "$TRIPLET")"
[ "$ports" = "$PORTS" ] || die "puertos inesperados: $ports (esperados: $PORTS)"

triplet_dir="$install_root/$TRIPLET"
built="$triplet_dir/tools/tesseract/tesseract"
[ -x "$built" ] || die "no se genero $built"
extra="$(find "$(dirname "$built")" -name '*.dylib' | head -n 5)"
[ -z "$extra" ] || die "tesseract no es autonomo: hay bibliotecas junto a el ($extra)"
ensure_signed "$built"
assert_macho "$built"

ver="$("$built" --version 2>&1)" || die 'tesseract --version fallo'
case "$ver" in *"tesseract $TESS_VERSION"* | *"tesseract v$TESS_VERSION"*) ;; *) die "version inesperada de tesseract: $ver" ;; esac
case "$ver" in *"leptonica-$LEPT_VERSION"*) ;; *) die "version inesperada de leptonica: $ver" ;; esac
if printf '%s' "$ver" | grep -q -i -E 'libcurl|libarchive'; then die "tesseract trae curl o libarchive: $ver"; fi

# Descargas a una carpeta temporal nueva: a vendor/ solo llega lo verificado.
tmp="$(new_tmp tessdata)"
for d in "${DOWNLOADS[@]}"; do
    IFS='|' read -r url out size blob sha <<<"$d"
    f="$tmp/$(basename "$out")"
    fetch "$url" "$f"
    [ "$(file_size "$f")" = "$size" ] || die "$url: tamano $(file_size "$f"), esperado $size"
    [ "$(sha256_of "$f")" = "$sha" ] || die "$url: SHA-256 $(sha256_of "$f"), esperado $sha"
    [ "$(git_blob_of "$f")" = "$blob" ] || die "$url: blob $(git_blob_of "$f"), esperado $blob"
done

mkdir -p "$DEST"
# Sin sello hasta terminar: un fallo a medias no debe quedar como "ya esta".
rm -f "$STAMP"
reset_dirs "$DEST" bin tessdata licenses
cp "$built" "$DEST/bin/tesseract"
for d in "${DOWNLOADS[@]}"; do
    IFS='|' read -r _ out _ _ _ <<<"$d"
    cp "$tmp/$(basename "$out")" "$DEST/$out"
done
for p in ${PORTS//,/ }; do
    cp "$triplet_dir/share/$p/copyright" "$DEST/licenses/$p.txt"
done

{
    for p in ${PORTS//,/ }; do printf '%s=%s\n' "$p" "$(port_version "$vcpkg_root" "$p")"; done
    printf 'tessdata_fast=%s (eng, spa, osd; Apache-2.0)\n' "$TESSDATA_TAG"
    printf 'pdf.ttf=tesseract %s (Apache-2.0)\n' "$TESS_VERSION"
    printf 'vcpkg=%s   triplet=%s\n' "$VCPKG_COMMIT" "$TRIPLET"
    printf 'Sin curl, libarchive, gif, openjpeg ni webp; sin ScrollView ni OpenMP.\n'
    printf 'macOS arm64 (>= %s), firma ad hoc\n' "$MIN_MACOS"
} >"$DEST/VERSION"
printf '%s' "$WANT" >"$STAMP"
log "Tesseract $TESS_VERSION instalado en $DEST"
