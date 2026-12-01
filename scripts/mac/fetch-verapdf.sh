#!/usr/bin/env bash
# BORRADOR SIN PROBAR (nunca ejecutado en un Mac ni en CI): ver plan Fase 9, macOS aplazado.
# Prepara veraPDF (validador PDF/A) en vendor-dev/verapdf/, SOLO para pruebas de desarrollo. Igual
# que scripts/fetch-verapdf.ps1:
#
#   vendor-dev/verapdf/greenfield-apps-<version>.jar   la aplicacion completa (CLI y GUI) en un jar
#   vendor-dev/verapdf/VERSION                         version, origen, hash y licencia elegida
#
# Uso:
#   scripts/mac/fetch-verapdf.sh
#
# Origen: el artefacto oficial org.verapdf.apps:greenfield-apps de Maven Central, con su SHA-256
# fijado aqui y comprobado ademas contra el .sha256 que publica Maven Central junto al jar.
#
# veraPDF se ofrece con doble licencia (GPL-3.0-or-later o MPL-2.0); lo usamos bajo MPL-2.0. NUNCA
# se incluye en el paquete: vendor-dev/ esta en .gitignore y fuera de bundle.resources. Necesita
# Java 11+ ya instalado (java en el PATH o JAVA_HOME; en CI lo pone actions/setup-java); este
# script no instala Java.
#
# Solo se usa al preparar el entorno de desarrollo: la aplicacion no descarga nada.
set -euo pipefail
# shellcheck source=scripts/mac/common.sh
source "$(dirname "$0")/common.sh"

VERSION='1.28.2'
JAR_NAME="greenfield-apps-$VERSION.jar"
JAR_SHA256='687d4d8bcfec48c9f7e931cf78ed061f1eeccfba55d4cdc000ba9b4d8aa46ce6'
BASE="https://repo1.maven.org/maven2/org/verapdf/apps/greenfield-apps/$VERSION"

[ $# -eq 0 ] || die "opcion desconocida: $1"

DEST="$ROOT/vendor-dev/verapdf"
JAR="$DEST/$JAR_NAME"
STAMP="$DEST/.build"
WANT="$VERSION $JAR_SHA256"

java=''
if [ -n "${JAVA_HOME:-}" ] && [ -x "$JAVA_HOME/bin/java" ]; then
    java="$JAVA_HOME/bin/java"
elif command -v java >/dev/null 2>&1 && java -version >/dev/null 2>&1; then
    # /usr/bin/java existe aunque no haya ningun JDK: por eso se prueba `java -version`.
    java="$(command -v java)"
fi
[ -n "$java" ] || die 'No se encuentra Java (java en el PATH o JAVA_HOME): veraPDF lo necesita'

if [ -f "$JAR" ] && stamp_is "$STAMP" "$WANT" && [ "$(sha256_of "$JAR")" = "$JAR_SHA256" ]; then
    log "veraPDF $VERSION ya esta en $DEST"
    exit 0
fi

tmp="$(new_tmp verapdf)"
fetch "$BASE/$JAR_NAME.sha256" "$tmp/sum"
published="$(awk '{print tolower($1); exit}' "$tmp/sum")"
[ "$published" = "$JAR_SHA256" ] ||
    die "El SHA-256 publicado para $JAR_NAME ($published) no es el fijado ($JAR_SHA256)"
fetch_verified "$BASE/$JAR_NAME" "$tmp/$JAR_NAME" "$JAR_SHA256"

mkdir -p "$DEST"
# Sin sello hasta terminar: un fallo a medias no debe quedar como "ya esta".
rm -f "$STAMP"
rm -f "$DEST"/greenfield-apps-*.jar
cp "$tmp/$JAR_NAME" "$JAR"

# Monton limitado, como en Windows.
ver="$("$java" -Xmx256m -cp "$JAR" org.verapdf.apps.GreenfieldCliWrapper --version 2>&1)" ||
    die "veraPDF --version fallo: $ver"
case "$ver" in *"veraPDF $VERSION"*) ;; *) die "Version inesperada de veraPDF: $ver" ;; esac

cat >"$DEST/VERSION" <<EOF
verapdf=$VERSION   (https://verapdf.org, org.verapdf.apps:greenfield-apps en Maven Central)
$JAR_NAME SHA-256 $JAR_SHA256
Licencia: doble GPL-3.0-or-later / MPL-2.0; se usa bajo MPL-2.0. Solo herramienta de desarrollo: no se distribuye.
EOF
printf '%s' "$WANT" >"$STAMP"
log "veraPDF $VERSION instalado en $DEST"
