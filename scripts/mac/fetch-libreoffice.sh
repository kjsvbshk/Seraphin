#!/usr/bin/env bash
# Prepara LibreOffice en vendor/libreoffice/LibreOffice.app (macOS Apple Silicon) SIN instalarlo en
# el sistema: descarga el .dmg aarch64 oficial de The Document Foundation (misma version que
# Windows, SHA-256 fijado y comprobado ademas contra el que publica TDF), lo monta solo lectura,
# copia la app con `ditto` y desmonta.
#
# Uso:
#   scripts/mac/fetch-libreoffice.sh [--dmg <archivo .dmg ya descargado>] [--trim-only]
#   (--dmg reutiliza un .dmg; se verifica igualmente su SHA-256. --trim-only recorta y vuelve a
#   firmar una copia ya existente sin descargar nada.)
#
# Recorte, con las mismas decisiones que scripts/fetch-libreoffice.ps1: fuera ayuda, extensiones y
# diccionarios, Python (LibreOfficePython.framework y pyuno), Java, galeria, asistentes, temas de
# iconos salvo colibre, traducciones salvo es/en-US, fuentes GPL (Culmus, Linux Libertine G/Biolinum
# G, DejaVuMathTeXGyre) y la importacion de PDF: Poppler (GPL, prohibido) = `MacOS/xpdfimport` y sus
# datos, mas `libpdfimportlo.dylib` y `pdfimport.xcd`, que solo sirven a ese camino. El script falla
# si queda cualquier archivo *poppler*, *xpdf* o *pdfimport*, o un volcado *.dmp, o si falta algo
# que la conversion necesita. Conserva licencias, avisos y readmes.
#
# Recortar rompe la firma de TDF: la app se vuelve a firmar ad hoc (`codesign --force --deep -s -`)
# y se comprueba con `codesign --verify --deep --strict`. El .dmg principal de TDF solo trae la
# interfaz en en-US (el espanol es un paquete de idioma aparte, que no se usa: la conversion
# headless no muestra interfaz).
#
# Solo se usa al preparar vendor/: la aplicacion no descarga nada.
set -euo pipefail
# shellcheck source=scripts/mac/common.sh
source "$(dirname "$0")/common.sh"

LO_VERSION='26.8.3'
LO_FULL='26.8.3.1' # nombre del archivo historico (mismo .dmg, mismo SHA-256)
LO_SHA256='66524a2350123ab7dfd48c76be86f3e8e371fb2e2acb606cd0e734e9aa455454'
LO_URLS=(
    "https://download.documentfoundation.org/libreoffice/stable/$LO_VERSION/mac/aarch64/LibreOffice_${LO_VERSION}_MacOS_aarch64.dmg"
    "https://downloadarchive.documentfoundation.org/libreoffice/old/$LO_FULL/mac/aarch64/LibreOffice_${LO_FULL}_MacOS_aarch64.dmg"
)

dmg_path='' trim_only=0
while [ $# -gt 0 ]; do
    case "$1" in
    --dmg)
        [ $# -ge 2 ] || die '--dmg necesita una ruta'
        dmg_path="$2"
        shift
        ;;
    --trim-only) trim_only=1 ;;
    *) die "opcion desconocida: $1" ;;
    esac
    shift
done
require_macos_arm64

DEST="$ROOT/vendor/libreoffice"
APP="$DEST/LibreOffice.app"
SOFFICE="$APP/Contents/MacOS/soffice"
STAMP="$DEST/.version-macos"

# Lista corta de una carpeta para los mensajes de error (diagnostico en CI).
peek() { [ -d "$1" ] && (cd "$1" && ls -1 | head -n 40 | paste -s -d' ' -) || printf '(no existe)'; }

# Recorta la app $1. Todo lo que se borra es opcional para `soffice --headless --convert-to pdf`;
# sp-office lo verifica con sus pruebas.
trim() {
    local app="$1" c r fw m f lang base
    c="$app/Contents"
    r="$c/Resources"
    fw="$c/Frameworks"
    m="$c/MacOS"
    local rm_list=(
        "$r/help" "$r/sdk" "$r/gallery" "$r/wizards" "$r/config/wizard" "$r/template/wizard"
        # Java (equivale a program/classes de Windows).
        "$r/java"
        # Diccionarios y extensiones: ninguna hace falta para convertir.
        "$r/extensions"
        # Python (pyuno): soffice --convert-to no lo usa.
        "$fw/LibreOfficePython.framework" "$fw/libpyuno.dylib" "$fw/libpythonloaderlo.dylib"
        "$m/python" "$r/uno.py" "$r/pythonloader.py" "$r/pythonloader.unorc" "$r/pythonscript.py"
        "$r/__pycache__"
        # Importacion de PDF (PDF -> Office): xpdfimport es Poppler (GPL, prohibido) y
        # Resources/xpdfimport sus datos (poppler_data); libpdfimportlo y pdfimport.xcd solo sirven
        # a ese camino. Seraphin no usa LibreOffice para leer PDF.
        "$m/xpdfimport" "$fw/libpdfimportlo.dylib" "$r/xpdfimport" "$r/registry/pdfimport.xcd"
        # El programa que sube informes de fallos (la app no hace peticiones de red).
        "$m/minidump_upload"
    )
    for f in "${rm_list[@]}"; do rm -rf "$f"; done
    # Enlaces simbolicos: `tauri build` copia los recursos aplanandolos (los sustituye por copias,
    # urelibs duplicaria Frameworks) y el sello de este .app anidado dejaria de validar. Ninguno
    # lo usa la conversion: senddoc/unoinfo (utilidades), urelibs (atajo a Frameworks),
    # libjava_uno.jnilib (Java, recortado) y fbintl.conf (Firebird/Base).
    find "$app" -type l -delete
    # Volcados de fallos que pudieran haber quedado (nunca se empaquetan).
    find "$app" -name '*.dmp' -type f -delete
    # Fuentes solo GPL (con excepcion de fuentes) segun LICENSE.html de LibreOffice: Culmus (*CLM*),
    # Linux Libertine G / Biolinum G; y DejaVuMathTeXGyre (licencia no documentada).
    find "$r/fonts" -type f \( -name '*CLM*' -o -name 'LinLibertine*' -o -name 'LinBiolinum*' \
        -o -name 'DejaVuMathTeXGyre*' \) -delete 2>/dev/null || true
    # Temas de iconos: se deja el predeterminado (colibre).
    for f in "$r"/config/images_*.zip; do
        [ -e "$f" ] || continue
        case "$(basename "$f")" in images_colibre.zip | images_colibre_svg.zip) ;; *) rm -f "$f" ;; esac
    done
    # Traducciones de la interfaz: solo es y en-US.
    for f in "$r"/registry/Langpack-*.xcd; do
        [ -e "$f" ] || continue
        base="$(basename "$f" .xcd)"
        lang="${base#Langpack-}"
        case "$lang" in es | en-US | en_US) ;; *) rm -f "$f" ;; esac
    done
    for f in "$r"/resource/*; do
        [ -d "$f" ] || continue
        case "$(basename "$f")" in es | en-US | en_US | common) ;; *) rm -rf "$f" ;; esac
    done

    # Comprobacion posterior: el recorte nunca debe quitar lo que la conversion necesita.
    local need=(
        "$m/soffice" "$r/registry/main.xcd" "$r/filter" "$r/fonts/truetype"
        "$r/fonts/truetype/LiberationSans-Regular.ttf" "$r/fonts/truetype/Carlito-Regular.ttf"
        "$r/fonts/truetype/Caladea-Regular.ttf" "$r/fonts/truetype/DejaVuSans.ttf"
        "$r/registry/Langpack-en-US.xcd"
    )
    local missing=()
    for f in "${need[@]}"; do [ -e "$f" ] || missing+=("${f#"$app"/}"); done
    if [ -n "${missing[*]:-}" ]; then
        die "Tras recortar faltan: ${missing[*]}. Resources: $(peek "$r"). MacOS: $(peek "$m")"
    fi
    # Licencias y avisos de LibreOffice: tienen que viajar con la app.
    if [ -z "$(find "$c" -maxdepth 2 \( -iname 'LICENSE*' -o -iname 'license.txt' \) -print -quit)" ]; then
        die "no se encuentran las licencias de LibreOffice. Contents: $(peek "$c"). Resources: $(peek "$r")"
    fi
    # Y nunca debe quedar nada GPL (Poppler/xpdf) ni un volcado de fallos.
    local forbidden
    forbidden="$(find "$app" \( -iname '*poppler*' -o -iname '*xpdf*' -o -iname '*pdfimport*' \
        -o -name '*.dmp' \) -print | head -n 20)"
    [ -z "$forbidden" ] || die "Tras recortar siguen: $forbidden"
}

# Firma ad hoc de toda la app (recortar invalida la firma de TDF) y comprobacion estricta.
resign() {
    codesign --force --deep --sign - "$1"
    codesign --verify --deep --strict "$1" || die 'la firma ad hoc de LibreOffice.app no es valida'
}

# Arranca soffice sin interfaz y con un perfil temporal: comprueba que la app recortada funciona.
check_runs() {
    local profile out
    profile="$(new_tmp lo-profile)"
    out="$(run_with_timeout 180 "$SOFFICE" "-env:UserInstallation=file://$profile" --headless --version 2>&1)" ||
        die "soffice --version fallo: $out"
    case "$out" in *"LibreOffice $LO_VERSION"*) ;; *) die "version inesperada de LibreOffice: $out" ;; esac
    log "$out"
}

if [ "$trim_only" = 1 ]; then
    [ -x "$SOFFICE" ] || die "No hay LibreOffice en $DEST que recortar"
    trim "$APP"
    resign "$APP"
    log "Recortado $APP"
    exit 0
fi
if [ -x "$SOFFICE" ] && stamp_is "$STAMP" "$LO_VERSION $LO_SHA256"; then
    log "LibreOffice $LO_VERSION ya esta en $DEST"
    exit 0
fi

tmp="$(new_tmp libreoffice)"
if [ -n "$dmg_path" ]; then
    dmg="$dmg_path"
else
    dmg="$tmp/libreoffice.dmg"
    ok=0
    for u in "${LO_URLS[@]}"; do
        # El SHA-256 que publica TDF junto al archivo (mirrorbrain) tiene que ser el fijado.
        if fetch "$u.sha256" "$tmp/published" && fetch "$u" "$dmg"; then
            published="$(awk '{print $1; exit}' "$tmp/published")"
            [ "$published" = "$LO_SHA256" ] ||
                die "El SHA-256 publicado ($published) no es el fijado ($LO_SHA256)"
            ok=1
            break
        fi
        log 'No disponible; probando la siguiente URL'
    done
    [ "$ok" = 1 ] || die "No se pudo descargar LibreOffice $LO_VERSION de ninguna URL (el estable se retira al salir una version nueva). Busca el .dmg en downloadarchive.documentfoundation.org/libreoffice/old/ y pasa --dmg."
fi
got="$(sha256_of "$dmg")"
[ "$got" = "$LO_SHA256" ] || die "SHA-256 no coincide. Esperado $LO_SHA256, obtenido $got"

mnt="$tmp/mnt"
mkdir -p "$mnt"
# Montado solo lectura, sin Finder ni autoarranque; se desmonta siempre (tambien si algo falla).
sp_exit_hook() { hdiutil detach "$mnt" -force >/dev/null 2>&1 || true; }
hdiutil attach -nobrowse -readonly -noautoopen -mountpoint "$mnt" "$dmg" >&2
[ -d "$mnt/LibreOffice.app" ] || die "el .dmg no trae LibreOffice.app: $(peek "$mnt")"
stage="$tmp/stage"
mkdir -p "$stage"
ditto "$mnt/LibreOffice.app" "$stage/LibreOffice.app"
hdiutil detach "$mnt" >&2
# Sin atributo de cuarentena (no deberia haberlo: curl no lo pone).
xattr -dr com.apple.quarantine "$stage/LibreOffice.app" 2>/dev/null || true

trim "$stage/LibreOffice.app"
resign "$stage/LibreOffice.app"

rm -rf "$DEST"
mkdir -p "$DEST"
ditto "$stage/LibreOffice.app" "$APP"
check_runs
printf '%s' "$LO_VERSION $LO_SHA256" >"$STAMP"
log "LibreOffice $LO_VERSION en $APP"
