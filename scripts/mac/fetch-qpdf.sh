#!/usr/bin/env bash
# BORRADOR SIN PROBAR (nunca ejecutado en un Mac ni en CI): ver plan Fase 9, macOS aplazado.
# Prepara qpdf en vendor/qpdf/ para macOS Apple Silicon, con la misma version que Windows:
#   - bin/qpdf     un solo ejecutable: libqpdf y libjpeg-turbo enlazadas estaticamente; zlib y
#                  libc++ las del sistema
#   - licenses/    licencias de qpdf y de libjpeg-turbo
#
# Uso:
#   scripts/mac/fetch-qpdf.sh --vcpkg-root <checkout de vcpkg en el commit fijado>
#
# Origen: el tarball de fuentes oficial qpdf-<version>.tar.gz de https://github.com/qpdf/qpdf/releases,
# con su SHA-256 fijado aqui y comprobado ademas contra la lista que publica el proyecto
# (qpdf-<version>.sha256). El ZIP oficial para macOS no sirve: trae libqpdf aparte con OpenSSL de
# Homebrew dentro y la carpeta lib/ al lado. Se compila con CMake:
#   - crypto nativa de qpdf (sin OpenSSL ni GnuTLS: REQUIRE_CRYPTO_NATIVE, USE_IMPLICIT_CRYPTO=OFF);
#   - libqpdf estatica (BUILD_SHARED_LIBS=OFF);
#   - libjpeg-turbo estatica de vcpkg (mismo commit que Tesseract/libheif, triplete
#     arm64-osx-seraphin-static), con rutas explicitas: nada de pkg-config ni de Homebrew;
#   - zlib del SDK (/usr/lib/libz.1.dylib, parte de macOS);
#   - macOS 13 como minimo, arm64.
# El script falla si `otool -L` del ejecutable muestra algo que no sea de /usr/lib o /System, o si
# la version no es la esperada.
#
# Solo se usa al preparar vendor/: la aplicacion no descarga nada.
set -euo pipefail
# shellcheck source=scripts/mac/common.sh
source "$(dirname "$0")/common.sh"

VERSION='12.4.2'
TARBALL="qpdf-$VERSION.tar.gz"
TARBALL_SHA256='8a58af5b6141319287c1883bec8bd1bd545b7567b7fc5e6ce5d25a1c85f36397'
RELEASE="https://github.com/qpdf/qpdf/releases/download/v$VERSION"
# Los mismos textos que descarga scripts/fetch-qpdf.ps1 (aqui salen del tarball): se comprueban.
LICENSE_SHA256='cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30'
NOTICE_SHA256='b207f65a9e5491195ded63b2941199b19a4d30148871f2742c88eae7bfc513a6'
TRIPLET='arm64-osx-seraphin-static'
SPEC="libjpeg-turbo:$TRIPLET"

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

DEST="$ROOT/vendor/qpdf"
STAMP="$DEST/.build-macos"
WANT="$VERSION $TARBALL_SHA256 crypto=native $VCPKG_COMMIT $SPEC triplet=$(short_hash "$TRIPLETS_DIR/$TRIPLET.cmake")"

if [ -f "$DEST/bin/qpdf" ] && [ -f "$DEST/licenses/qpdf-LICENSE.txt" ] && stamp_is "$STAMP" "$WANT"; then
    log "qpdf ya esta en $DEST"
    exit 0
fi

command -v cmake >/dev/null 2>&1 || die 'falta cmake (brew install cmake)'

# --- libjpeg-turbo estatica (vcpkg) ---
vcpkg_root="$(cd "$vcpkg_root" && pwd)"
vcpkg_bootstrap "$vcpkg_root"
install_root="$ROOT/target/vcpkg-qpdf-macos"
"$vcpkg_root/vcpkg" install "$SPEC" --overlay-triplets="$TRIPLETS_DIR" \
    --x-install-root="$install_root" --clean-buildtrees-after-build --clean-packages-after-build \
    --no-print-usage || die 'vcpkg install fallo'
ports="$(installed_ports "$vcpkg_root/vcpkg" "$install_root" "$TRIPLET")"
[ "$ports" = 'libjpeg-turbo' ] || die "puertos inesperados para $TRIPLET: $ports (esperado: libjpeg-turbo)"
jpeg="$install_root/$TRIPLET"
[ -f "$jpeg/lib/libjpeg.a" ] && [ -f "$jpeg/include/jpeglib.h" ] || die "falta libjpeg.a o jpeglib.h en $jpeg"
jpeg_ver="$(port_version "$vcpkg_root" libjpeg-turbo)"

# --- fuentes de qpdf, verificadas ---
tmp="$(new_tmp qpdf)"
fetch "$RELEASE/qpdf-$VERSION.sha256" "$tmp/sums"
published="$(awk -v f="$TARBALL" '$2==f || $2=="*"f {print $1}' "$tmp/sums")"
[ "$published" = "$TARBALL_SHA256" ] ||
    die "el SHA-256 publicado para $TARBALL ($published) no es el fijado ($TARBALL_SHA256)"
fetch_verified "$RELEASE/$TARBALL" "$tmp/$TARBALL" "$TARBALL_SHA256"
tar -xzf "$tmp/$TARBALL" -C "$tmp"
src="$tmp/qpdf-$VERSION"
[ "$(sha256_of "$src/LICENSE.txt")" = "$LICENSE_SHA256" ] || die 'LICENSE.txt de qpdf no es el esperado'
[ "$(sha256_of "$src/NOTICE.md")" = "$NOTICE_SHA256" ] || die 'NOTICE.md de qpdf no es el esperado'

# --- compilacion ---
sdk="$(xcrun --sdk macosx --show-sdk-path)"
[ -f "$sdk/usr/lib/libz.tbd" ] || die "no esta la zlib del SDK en $sdk"
# pkg-config sin rutas: que no encuentre la libjpeg ni la zlib de Homebrew.
empty_pc="$tmp/no-pkgconfig"
mkdir -p "$empty_pc"
export PKG_CONFIG_LIBDIR="$empty_pc" PKG_CONFIG_PATH=''
build="$tmp/build"
cmake -S "$src" -B "$build" -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_OSX_DEPLOYMENT_TARGET="$MIN_MACOS" \
    -DCMAKE_OSX_SYSROOT="$sdk" \
    "-DCMAKE_IGNORE_PREFIX_PATH=/opt/homebrew;/usr/local" \
    -DBUILD_SHARED_LIBS=OFF -DBUILD_STATIC_LIBS=ON \
    -DUSE_IMPLICIT_CRYPTO=OFF -DREQUIRE_CRYPTO_NATIVE=ON \
    -DSTATIC_JPEG=ON -DLIBJPEG_H_PATH="$jpeg/include" -DLIBJPEG_LIB_PATH="$jpeg/lib/libjpeg.a" \
    -DZLIB_H_PATH="$sdk/usr/include" -DZLIB_LIB_PATH="$sdk/usr/lib/libz.tbd" \
    -DBUILD_DOC=OFF -DINSTALL_MANUAL=OFF -DINSTALL_EXAMPLES=OFF >&2 || die 'cmake (configuracion) fallo'
cmake --build "$build" --target qpdf --parallel "$(sysctl -n hw.ncpu)" >&2 || die 'cmake (compilacion) fallo'
exe="$build/qpdf/qpdf"
[ -x "$exe" ] || die "no se genero $exe"
strip -x "$exe"
codesign --force --sign - "$exe"
assert_macho "$exe"
# Crypto nativa y libjpeg dentro: ni OpenSSL ni GnuTLS ni una libjpeg dinamica.
if macho_deps "$exe" | grep -q -i -E 'ssl|crypto|gnutls|jpeg|qpdf'; then
    die "qpdf carga bibliotecas no esperadas: $(macho_deps "$exe" | paste -s -d' ' -)"
fi

ver="$("$exe" --version)" || die 'qpdf --version fallo'
case "$ver" in
"qpdf version $VERSION"*) ;;
*) die "version inesperada de qpdf: $ver" ;;
esac

mkdir -p "$DEST"
# Sin sello hasta terminar: un fallo a medias no debe quedar como "ya esta".
rm -f "$STAMP"
reset_dirs "$DEST" bin licenses
cp "$exe" "$DEST/bin/qpdf"
cp "$src/LICENSE.txt" "$DEST/licenses/qpdf-LICENSE.txt"
cp "$src/NOTICE.md" "$DEST/licenses/qpdf-NOTICE.md"
cp "$jpeg/share/libjpeg-turbo/copyright" "$DEST/licenses/libjpeg-turbo.txt"
cat >"$DEST/VERSION" <<EOF
qpdf=$VERSION   (https://github.com/qpdf/qpdf, Apache-2.0; compilado de $TARBALL SHA-256 $TARBALL_SHA256)
crypto nativa de qpdf (sin OpenSSL ni GnuTLS); libqpdf estatica
libjpeg-turbo=$jpeg_ver   (IJG y BSD-3-Clause, estatica; vcpkg=$VCPKG_COMMIT triplet=$TRIPLET)
zlib: la del sistema (/usr/lib/libz.1.dylib)
macOS arm64 (>= $MIN_MACOS), firma ad hoc
EOF
printf '%s' "$WANT" >"$STAMP"
log "qpdf $VERSION instalado en $DEST"
