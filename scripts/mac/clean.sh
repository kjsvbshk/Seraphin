#!/usr/bin/env bash
# Borra todo lo que generan los scripts de motores para macOS (scripts/mac/fetch-*.sh).
#
# Uso:
#   scripts/mac/clean.sh [--dry-run] [--yes] [--brew] [--target]
#
#   (sin opciones)  borra .mac-build/ (vcpkg, cache binaria, descargas, temporales) y las salidas
#                   NO versionadas de vendor/ y vendor-dev/ (bin/, tessdata/, libreoffice/,
#                   verapdf/, sellos y licenses-macos/). Solo toca archivos ignorados por git
#                   (`git clean -X`): licenses/ y VERSION de Windows, que estan versionados, no se tocan.
#   --brew          ademas, desinstala las formulas de Homebrew que instalo este proceso (las que
#                   figuran en .mac-build/brew-installed.txt; las que ya estaban no se tocan).
#   --target        ademas, `cargo clean` (borra target/).
#   --dry-run       solo lista lo que se borraria; no borra nada ni pide confirmacion.
#   --yes           no pide confirmacion.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
BREW_LIST="$ROOT/.mac-build/brew-installed.txt"

dry=0 yes=0 brew=0 target=0
for a in "$@"; do
    case "$a" in
    --dry-run) dry=1 ;;
    --yes) yes=1 ;;
    --brew) brew=1 ;;
    --target) target=1 ;;
    -h | --help)
        sed -n '2,15p' "$0"
        exit 0
        ;;
    *)
        echo "opcion desconocida: $a" >&2
        exit 1
        ;;
    esac
done

# Formulas a desinstalar: se lee ANTES de borrar .mac-build/.
formulas=()
if [ "$brew" = 1 ]; then
    if [ -f "$BREW_LIST" ]; then
        while IFS= read -r f; do [ -n "$f" ] && formulas+=("$f"); done <"$BREW_LIST"
    else
        echo "No hay $BREW_LIST: no se desinstala nada de Homebrew." >&2
    fi
fi

echo "== Se borrara =="
[ -d .mac-build ] && echo "  .mac-build/ ($(du -sh .mac-build | cut -f1))"
# -n: lista sin borrar. -X: solo archivos ignorados. Nunca archivos versionados.
git clean -ndX -- vendor vendor-dev | sed 's/^Would remove /  /'
[ "${#formulas[@]}" -gt 0 ] && echo "  brew uninstall: ${formulas[*]}"
[ "$target" = 1 ] && echo "  cargo clean (target/)"

if [ "$dry" = 1 ]; then
    echo "(--dry-run: no se ha borrado nada)"
    exit 0
fi
if [ "$yes" = 0 ]; then
    printf 'Continuar? [s/N] '
    read -r ans
    case "$ans" in s | S | si | SI | y | Y) ;; *)
        echo 'Cancelado.'
        exit 1
        ;;
    esac
fi

git clean -fdX -- vendor vendor-dev
rm -rf .mac-build
if [ "${#formulas[@]}" -gt 0 ]; then brew uninstall "${formulas[@]}"; fi
if [ "$target" = 1 ]; then cargo clean; fi
echo 'Limpio.'
