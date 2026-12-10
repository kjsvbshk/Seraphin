# shellcheck shell=bash
# Funciones comunes de los scripts de motores para macOS (scripts/mac/fetch-*.sh). Se carga con
# `source`; no se ejecuta sola.
#
# Compatible con el bash 3.2 de macOS: sin arrays asociativos ni `mapfile`, y los arrays que pueden
# quedar vacios se expanden con `${a[@]+"${a[@]}"}` (con `set -u`, bash 3.2 da por no definido un
# array vacio).
#
# Solo se usa al preparar vendor/: la aplicacion no descarga nada.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TRIPLETS_DIR="$ROOT/scripts/vcpkg-triplets"
# El mismo commit de vcpkg que los scripts de Windows (scripts/fetch-vendor.ps1, fetch-tesseract.ps1).
VCPKG_COMMIT='ba33ef1a2fb3c6519e819cd767bb8fd1677f1323'
# Minimo de la app (tauri.macos.conf.json, minimumSystemVersion).
MIN_MACOS='13.0'
export MACOSX_DEPLOYMENT_TARGET="$MIN_MACOS"

# Todo lo que se descarga o compila para preparar los motores vive en UNA carpeta ignorada por git
# (.mac-build/), que scripts/mac/clean.sh borra entera. Nada va a ~/.cache, ~/Library ni /usr/local.
MAC_BUILD="$ROOT/.mac-build"
mkdir -p "$MAC_BUILD/vcpkg-binary-cache" "$MAC_BUILD/vcpkg-downloads" "$MAC_BUILD/tmp" "$MAC_BUILD/home"
export VCPKG_DEFAULT_BINARY_CACHE="$MAC_BUILD/vcpkg-binary-cache"
export VCPKG_DOWNLOADS="$MAC_BUILD/vcpkg-downloads"
export VCPKG_DISABLE_METRICS=1
export TMPDIR="$MAC_BUILD/tmp"
export XDG_CACHE_HOME="$MAC_BUILD/home/.cache"
export XDG_DATA_HOME="$MAC_BUILD/home/.local/share"
export XDG_CONFIG_HOME="$MAC_BUILD/home/.config"

log() { printf '%s\n' "$*" >&2; }
die() {
    printf 'ERROR: %s\n' "$*" >&2
    exit 1
}

require_macos_arm64() {
    [ "$(uname -s)" = Darwin ] || die 'este script es solo para macOS'
    [ "$(uname -m)" = arm64 ] || die 'este script es solo para Apple Silicon (arm64)'
}

sha256_of() { shasum -a 256 "$1" | awk '{print $1}'; }

# SHA-1 de blob de git (el que publica el arbol de una etiqueta en GitHub).
git_blob_of() { git hash-object --no-filters "$1"; }

file_size() { stat -f %z "$1"; }

# fetch <url> <archivo>: solo HTTPS, con reintentos.
fetch() {
    log "Descargando $1"
    curl --fail --location --silent --show-error --retry 3 --retry-delay 5 \
        --proto '=https' --proto-redir '=https' --tlsv1.2 -o "$2" "$1"
}

# fetch_verified <url> <archivo> <sha256>
fetch_verified() {
    fetch "$1" "$2"
    local got
    got="$(sha256_of "$2")"
    [ "$got" = "$3" ] || die "$1: SHA-256 $got, esperado $3"
}

# Temporales del proceso: todo se descarga y se comprueba ahi; a vendor/ solo llega lo verificado.
# Se borran al salir. Un script puede definir `sp_exit_hook` (p. ej. para desmontar un .dmg), que
# corre antes del borrado.
SP_TMP_ROOT="$(mktemp -d "$MAC_BUILD/tmp/vendor.XXXXXX")"
_sp_cleanup() {
    if declare -F sp_exit_hook >/dev/null; then sp_exit_hook || true; fi
    rm -rf "$SP_TMP_ROOT"
}
trap _sp_cleanup EXIT

# Carpeta temporal nueva dentro de SP_TMP_ROOT.
new_tmp() { mktemp -d "$SP_TMP_ROOT/$1.XXXXXX"; }

# stamp_is <archivo> <contenido>: el sello existe y dice exactamente eso.
stamp_is() { [ -f "$1" ] && [ "$(cat "$1")" = "$2" ]; }

# Huella corta de un archivo (para los sellos: si cambia el triplete, se recompila).
short_hash() { sha256_of "$1" | cut -c1-12; }

# vcpkg_bootstrap <raiz>: comprueba el commit y deja el ejecutable `vcpkg` listo.
vcpkg_bootstrap() {
    local root="$1" head
    [ -d "$root" ] || die "no existe la carpeta de vcpkg: $root"
    head="$(git -C "$root" rev-parse HEAD)"
    [ "$head" = "$VCPKG_COMMIT" ] ||
        die "vcpkg esta en $head; debe estar en $VCPKG_COMMIT (git -C '$root' checkout $VCPKG_COMMIT)"
    if [ ! -x "$root/vcpkg" ]; then
        "$root/bootstrap-vcpkg.sh" -disableMetrics >&2 || die 'bootstrap de vcpkg fallo'
    fi
    export VCPKG_DISABLE_METRICS=1
}

# port_version <raiz de vcpkg> <puerto>: version declarada en ports/<puerto>/vcpkg.json.
port_version() {
    local json="$1/ports/$2/vcpkg.json" key v
    for key in version version-semver version-string version-date; do
        if v="$(plutil -extract "$key" raw -o - "$json" 2>/dev/null)" && [ -n "$v" ]; then
            printf '%s\n' "$v"
            return 0
        fi
    done
    die "no se pudo leer la version de $json"
}

# installed_ports <exe vcpkg> <install-root> <triplete>: puertos instalados para ese triplete
# (sin features ni los ayudantes del host), ordenados y separados por comas.
installed_ports() {
    "$1" list --x-install-root="$2" |
        sed -n "s/^\([a-z0-9-]*\)\(\[[^]]*\]\)\{0,1\}:$3[[:space:]].*/\1/p" |
        sort -u | paste -s -d, -
}

# --- Mach-O ---------------------------------------------------------------------------------------

# Bibliotecas que carga un Mach-O (sin su propio nombre de instalacion, si es una dylib).
macho_deps() {
    local id
    id="$(otool -D "$1" | tail -n +2)"
    otool -L "$1" | tail -n +2 | awk '{print $1}' | while IFS= read -r d; do
        [ -n "$id" ] && [ "$d" = "$id" ] && continue
        printf '%s\n' "$d"
    done
}

# Entradas LC_RPATH de un Mach-O, una por linea.
rpaths() { otool -l "$1" | awk '$1=="cmd"{r=($2=="LC_RPATH")} r&&$1=="path"{print $2}'; }

# assert_macho <archivo> [<nombre permitido junto a el> ...]: arm64, minimo <= macOS 13, firmado
# (ad hoc basta) y solo carga bibliotecas del sistema (/usr/lib, /System) o, si se indican,
# `@loader_path/<nombre>` de los archivos que viajan con el.
assert_macho() {
    local f="$1" name d ok allowed minos
    shift
    [ "$(lipo -archs "$f")" = arm64 ] || die "$f no es solo arm64 ($(lipo -archs "$f"))"
    minos="$(otool -l "$f" | awk '/LC_BUILD_VERSION/{b=1} b&&$1=="minos"{print $2; exit}')"
    [ -n "$minos" ] || die "$f no declara LC_BUILD_VERSION/minos"
    # Comparacion de versiones X.Y con sort -V: el minimo del binario no puede pasar de MIN_MACOS.
    [ "$(printf '%s\n%s\n' "$minos" "$MIN_MACOS" | sort -V | tail -n 1)" = "$MIN_MACOS" ] ||
        die "$f exige macOS $minos (> $MIN_MACOS)"
    codesign --verify --strict "$f" 2>/dev/null || die "$f no tiene una firma valida"
    while IFS= read -r d; do
        case "$d" in
        /usr/lib/* | /System/Library/*) continue ;;
        esac
        ok=0
        for allowed in "$@"; do
            [ "$d" = "@loader_path/$allowed" ] && ok=1
        done
        [ "$ok" = 1 ] || die "$f carga $d, que no es del sistema ni viaja con el"
    done < <(macho_deps "$f")
    # Ni rutas absolutas (de la compilacion o de Homebrew) en LC_RPATH.
    if rpaths "$f" | grep -q '^/'; then
        die "$f tiene LC_RPATH absolutos: $(rpaths "$f" | paste -s -d' ' -)"
    fi
    log "$(basename "$f"): arm64, macOS >= $minos, depende de: $(macho_deps "$f" | paste -s -d' ' -)"
}

# Firma ad hoc si el binario no trae una firma valida (Apple Silicon no carga codigo sin firmar).
ensure_signed() {
    if ! codesign --verify --strict "$1" 2>/dev/null; then
        log "firmando ad hoc $(basename "$1")"
        codesign --force --sign - "$1"
    fi
}

# Vacia y crea las subcarpetas indicadas de un destino (no deja archivos de versiones anteriores).
reset_dirs() {
    local dest="$1" d
    shift
    for d in "$@"; do
        rm -rf "${dest:?}/$d"
        mkdir -p "$dest/$d"
    done
}

# run_with_timeout <segundos> <orden...> (macOS no trae `timeout`).
run_with_timeout() {
    local secs="$1"
    shift
    perl -e 'alarm shift; exec @ARGV or die "exec: $!"' "$secs" "$@"
}
