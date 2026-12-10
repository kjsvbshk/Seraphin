#!/usr/bin/env bash
# Prepara vendor/libheif/ en macOS Apple Silicon: libheif + libde265 (LGPL-3.0) como bibliotecas
# dinamicas APARTE, que la app carga en tiempo de ejecucion (crates/sp-convert/src/engines/heif.rs):
#   - bin/libheif.1.dylib   (nombre que busca heif.rs)
#   - bin/libde265.<n>.dylib (la encuentra libheif por `@loader_path`)
#   - licenses-macos/       licencias LGPL de las dos
#
# Uso:
#   scripts/mac/fetch-libheif.sh --vcpkg-root <checkout de vcpkg en el commit fijado>
#
# Igual que en Windows (scripts/fetch-vendor.ps1): vcpkg en el mismo commit, `libheif[core,libde265]`,
# es decir, SIN encoders (nada de x265/GPL ni de ningun otro codec de codificacion), solo el
# decodificador HEVC libde265. Triplete propio scripts/vcpkg-triplets/arm64-osx-seraphin.cmake
# (dinamico, macOS 13, solo Release). El script falla si el resultado no es exactamente libheif +
# libde265, si menciona x265/kvazaar/x264 o si hay plugins.
#
# Despues de copiar: nombre de instalacion `@loader_path/<archivo>` en las dos, la referencia de
# libheif a libde265 pasa a `@loader_path/...`, se quitan los LC_RPATH de la compilacion y se firman
# ad hoc (`codesign -f -s -`). Se comprueba con otool que solo cargan bibliotecas del sistema y la
# una a la otra.
set -euo pipefail
# shellcheck source=scripts/mac/common.sh
source "$(dirname "$0")/common.sh"

TRIPLET='arm64-osx-seraphin'
SPEC="libheif[core,libde265]:$TRIPLET"
HEIF_FILE='libheif.1.dylib' # crates/sp-convert/src/engines/heif.rs (LIBHEIF_FILE)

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

DEST="$ROOT/vendor/libheif"
STAMP="$DEST/.build-macos"
WANT="$VCPKG_COMMIT $SPEC triplet=$(short_hash "$TRIPLETS_DIR/$TRIPLET.cmake") loader_path"

if [ -f "$DEST/bin/$HEIF_FILE" ] && stamp_is "$STAMP" "$WANT"; then
    log "libheif ya esta en $DEST"
    exit 0
fi

vcpkg_root="$(cd "$vcpkg_root" && pwd)"
vcpkg_bootstrap "$vcpkg_root"
install_root="$MAC_BUILD/vcpkg-libheif-macos"
"$vcpkg_root/vcpkg" install "$SPEC" --overlay-triplets="$TRIPLETS_DIR" \
    --x-install-root="$install_root" --no-print-usage || die 'vcpkg install fallo'

ports="$(installed_ports "$vcpkg_root/vcpkg" "$install_root" "$TRIPLET")"
[ "$ports" = 'libde265,libheif' ] ||
    die "puertos inesperados para $TRIPLET: $ports (esperados: libde265,libheif)"

triplet_dir="$install_root/$TRIPLET"
[ ! -e "$triplet_dir/plugins" ] || die "hay plugins de libheif en $triplet_dir/plugins: abortado"

# Bibliotecas reales (no enlaces simbolicos) de lib/: exactamente una de cada.
heif_real='' de265_real=''
for f in "$triplet_dir"/lib/*.dylib; do
    [ -L "$f" ] && continue
    case "$(basename "$f")" in
    libheif.*) [ -z "$heif_real" ] || die "dos libheif: $heif_real y $f"; heif_real="$f" ;;
    libde265.*) [ -z "$de265_real" ] || die "dos libde265: $de265_real y $f"; de265_real="$f" ;;
    *) die "biblioteca inesperada: $(basename "$f"). Revisa que no entre ningun codec extra." ;;
    esac
done
[ -n "$heif_real" ] && [ -n "$de265_real" ] || die 'faltan libheif o libde265 en lib/'
for f in "$heif_real" "$de265_real"; do
    if grep -a -i -q -E 'x265|kvazaar|x264' "$f"; then die "$(basename "$f") menciona un encoder (GPL): abortado"; fi
done

# Nombres con que se distribuyen: libheif con el que busca heif.rs; libde265 con su nombre de
# instalacion (el que libheif tiene grabado).
de265_id="$(otool -D "$de265_real" | tail -n +2)"
de265_name="$(basename "$de265_id")"
case "$de265_name" in libde265*.dylib) ;; *) die "nombre de instalacion inesperado de libde265: $de265_id" ;; esac
# vcpkg instala la real como libheif.<version completa>.dylib (con enlaces libheif.1.dylib y
# libheif.dylib); aqui se copia con el nombre que busca heif.rs.
[ -L "$triplet_dir/lib/$HEIF_FILE" ] || [ -f "$triplet_dir/lib/$HEIF_FILE" ] || die "falta lib/$HEIF_FILE en vcpkg"

tmp="$(new_tmp libheif)"
mkdir -p "$tmp/bin"
cp "$heif_real" "$tmp/bin/$HEIF_FILE"
cp "$de265_real" "$tmp/bin/$de265_name"
chmod u+w "$tmp/bin/"*

# Nombres relativos a la carpeta de la propia biblioteca y sin LC_RPATH de la compilacion.
for f in "$tmp/bin/$HEIF_FILE" "$tmp/bin/$de265_name"; do
    install_name_tool -id "@loader_path/$(basename "$f")" "$f"
    while IFS= read -r rp; do
        install_name_tool -delete_rpath "$rp" "$f"
    done < <(rpaths "$f")
done
de265_ref="$(macho_deps "$tmp/bin/$HEIF_FILE" | grep 'libde265' || true)"
[ "$(printf '%s\n' "$de265_ref" | grep -c .)" = 1 ] || die "libheif no enlaza una sola libde265: $de265_ref"
install_name_tool -change "$de265_ref" "@loader_path/$de265_name" "$tmp/bin/$HEIF_FILE"
for f in "$tmp/bin/$HEIF_FILE" "$tmp/bin/$de265_name"; do
    codesign --force --sign - "$f"
    assert_macho "$f" "$HEIF_FILE" "$de265_name"
done

# Que carga de verdad (dlopen resuelve libde265 por @loader_path) y es la version esperada.
heif_ver="$(port_version "$vcpkg_root" libheif)"
de_ver="$(port_version "$vcpkg_root" libde265)"
if command -v python3 >/dev/null 2>&1; then
    got="$(python3 -I -c 'import ctypes,sys
lib = ctypes.CDLL(sys.argv[1])
lib.heif_get_version.restype = ctypes.c_char_p
print(lib.heif_get_version().decode())' "$tmp/bin/$HEIF_FILE")" || die 'no se pudo cargar libheif'
    [ "$got" = "$heif_ver" ] || die "libheif dice ser $got; se esperaba $heif_ver"
    log "libheif carga y es la $got"
else
    log 'python3 no esta: no se comprobo la carga de libheif'
fi

mkdir -p "$DEST"
rm -f "$STAMP"
reset_dirs "$DEST" bin licenses-macos
cp "$tmp/bin/"* "$DEST/bin/"
cp "$triplet_dir/share/libheif/copyright" "$DEST/licenses-macos/libheif-LGPL-3.0.txt"
cp "$triplet_dir/share/libde265/copyright" "$DEST/licenses-macos/libde265-LGPL-3.0.txt"
cat >"$DEST/VERSION-macos" <<EOF
libheif=$heif_ver   (https://github.com/strukturag/libheif, LGPL-3.0-only)
libde265=$de_ver   (https://github.com/strukturag/libde265, LGPL-3.0)
vcpkg=$VCPKG_COMMIT   spec=$SPEC
Sin encoders: ni x265 ni ningun componente GPL. Solo decodificacion.
macOS arm64 (>= $MIN_MACOS): $HEIF_FILE + $de265_name, enlazadas entre si por @loader_path; firma ad hoc.
EOF
printf '%s' "$WANT" >"$STAMP"
log "libheif $heif_ver + libde265 $de_ver instalados en $DEST"
