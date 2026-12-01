#!/usr/bin/env bash
# Publica los fallos de las pruebas como anotaciones y en el resumen del run (los registros
# completos piden autenticación). Uso: ci-failures.sh <registro de pruebas> <etiqueta>
log=$1
label=$2
[ -f "$log" ] || exit 0
enc() { sed -e 's/%/%25/g' -e 's/\r//g' | awk '{printf "%s%%0A", $0}'; }
# Cada anotación se corta a 4 KB: una con la lista de lo que falló y otra con el detalle de los
# primeros fallos.
list=$(grep -E "^test .* FAILED|to rerun pass|^Fallaron" "$log" | head -60 | enc)
echo "::error title=Pruebas fallidas (${label})::${list}"
detail=$(grep -E -A3 "panicked at|could not compile" "$log" | head -80 | enc)
echo "::error title=Detalle (${label})::${detail}"
{
  echo "### Pruebas fallidas (${label})"
  echo '```'
  grep -E -A3 "panicked at|^test .* FAILED|^error|could not compile|^---- " "$log" | head -200
  echo '```'
} >> "$GITHUB_STEP_SUMMARY"
