#!/usr/bin/env bash
# Regenera los certificados de prueba de `sp-sign` (solo pruebas; identidades ficticias).
# Uso (Git Bash, con el openssl que trae Git for Windows):
#   bash tests/fixtures/sign/generate.sh
# Las claves privadas solo existen dentro de los .pfx (protegidos con contraseña); los PEM
# intermedios se crean en una carpeta temporal que se borra al terminar. RSA/EC son aleatorios:
# se regenera algo equivalente (mismos nombres, fechas, usos y contraseñas), no los mismos bytes.
set -euo pipefail

OPENSSL="${OPENSSL:-openssl}"
OUT="$(cd "$(dirname "$0")" && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
cd "$WORK"
export MSYS_NO_PATHCONV=1

PW='Seraphin-prueba-1'
PW_ACENTOS='contraseña-Ñandú-áé'
VALID_FROM='20260101000000Z'
VALID_TO='20460101000000Z'

mkdir newcerts
: > index.txt
echo 1000 > serial
cat > ca.cnf <<'EOF'
[ ca ]
default_ca = CA_default
[ CA_default ]
dir = .
database = index.txt
new_certs_dir = newcerts
serial = serial
default_md = sha256
policy = policy_any
unique_subject = no
copy_extensions = none
email_in_dn = no
[ policy_any ]
commonName = supplied
organizationName = optional
countryName = optional
[ v3_ca ]
basicConstraints = critical,CA:true
keyUsage = critical,keyCertSign,cRLSign
subjectKeyIdentifier = hash
[ v3_leaf ]
basicConstraints = CA:false
keyUsage = critical,digitalSignature,nonRepudiation
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid
[ v3_eku_server ]
basicConstraints = CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = serverAuth
subjectKeyIdentifier = hash
[ v3_eku_docs ]
basicConstraints = CA:false
keyUsage = critical,digitalSignature,nonRepudiation
extendedKeyUsage = 1.3.6.1.5.5.7.3.36
subjectKeyIdentifier = hash
[ v3_nosign ]
basicConstraints = CA:false
keyUsage = critical,keyEncipherment
subjectKeyIdentifier = hash
EOF

key_rsa() { "$OPENSSL" genpkey -algorithm RSA -pkeyopt "rsa_keygen_bits:$2" -out "$1.key"; }
key_ec() {
  "$OPENSSL" genpkey -algorithm EC -pkeyopt "ec_paramgen_curve:$2" \
    -pkeyopt ec_param_enc:named_curve -out "$1.key"
}

# csr NOMBRE "CN": el DN va en un archivo (UTF-8) para no depender de la línea de órdenes.
csr() {
  printf '[ req ]\ndistinguished_name = dn\nprompt = no\nutf8 = yes\nstring_mask = utf8only\n[ dn ]\nC = ES\nO = Seraphin Pruebas\nCN = %s\n' "$2" > "$1.req.cnf"
  "$OPENSSL" req -new -utf8 -config "$1.req.cnf" -key "$1.key" -out "$1.csr"
}

# selfsigned NOMBRE EXTENSIONES DESDE HASTA
selfsigned() {
  "$OPENSSL" ca -batch -notext -utf8 -preserveDN -config ca.cnf -selfsign -keyfile "$1.key" \
    -in "$1.csr" -out "$1.pem" -extensions "$2" -startdate "$3" -enddate "$4"
}

# issued NOMBRE EMISOR EXTENSIONES
issued() {
  "$OPENSSL" ca -batch -notext -utf8 -preserveDN -config ca.cnf -cert "$2.pem" -keyfile "$2.key" \
    -in "$1.csr" -out "$1.pem" -extensions "$3" -startdate "$VALID_FROM" -enddate "$VALID_TO"
}

# pfx NOMBRE ARCHIVO CONTRASEÑA [opciones de pkcs12...]
pfx() {
  local name="$1" file="$2" pw="$3"
  shift 3
  local passout='pass:'
  if [ -n "$pw" ]; then
    printf '%s' "$pw" > pass.txt
    passout='file:pass.txt'
  fi
  "$OPENSSL" pkcs12 -export -inkey "$name.key" -in "$name.pem" -name "$name" \
    -passout "$passout" "$@" -out "$OUT/$file"
}

# Autofirmados válidos de 2026 a 2046.
key_rsa rsa2048 2048;  csr rsa2048 'Prueba Seraphin RSA 2048'
selfsigned rsa2048 v3_leaf "$VALID_FROM" "$VALID_TO"; pfx rsa2048 rsa2048.pfx "$PW"
key_rsa rsa4096 4096;  csr rsa4096 'Prueba Seraphin RSA 4096'
selfsigned rsa4096 v3_leaf "$VALID_FROM" "$VALID_TO"; pfx rsa4096 rsa4096.pfx "$PW"
key_ec ecp256 P-256;   csr ecp256 'Prueba Seraphin ECDSA P-256'
selfsigned ecp256 v3_leaf "$VALID_FROM" "$VALID_TO"; pfx ecp256 ec-p256.pfx "$PW"
key_ec ecp384 P-384;   csr ecp384 'Prueba Seraphin ECDSA P-384'
selfsigned ecp384 v3_leaf "$VALID_FROM" "$VALID_TO"; pfx ecp384 ec-p384.pfx "$PW"

# Contraseña con acentos (UTF-8 -> BMPString) y nombre con acentos.
key_rsa acentos 2048;  csr acentos 'Firmante de Prueba Ñandú'
selfsigned acentos v3_leaf "$VALID_FROM" "$VALID_TO"; pfx acentos acentos.pfx "$PW_ACENTOS"

# Contraseña vacía.
key_rsa vacia 2048;    csr vacia 'Prueba Seraphin sin contraseña'
selfsigned vacia v3_leaf "$VALID_FROM" "$VALID_TO"; pfx vacia vacia.pfx ''

# Cifrado antiguo (3DES + MAC SHA-1), como los que exporta Windows por defecto.
key_rsa legado 2048;   csr legado 'Prueba Seraphin 3DES'
selfsigned legado v3_leaf "$VALID_FROM" "$VALID_TO"
pfx legado legado-3des.pfx "$PW" -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1

# Caducado (2020-2021) y aún no válido (2044-2046).
key_rsa caducado 2048; csr caducado 'Prueba Seraphin caducado'
selfsigned caducado v3_leaf 20200101000000Z 20210101000000Z; pfx caducado caducado.pfx "$PW"
key_rsa futuro 2048;   csr futuro 'Prueba Seraphin futuro'
selfsigned futuro v3_leaf 20440101000000Z "$VALID_TO"; pfx futuro futuro.pfx "$PW"

# Sin uso de clave para firmar (solo keyEncipherment): se rechaza.
key_rsa nosign 2048;   csr nosign 'Prueba Seraphin sin firma'
selfsigned nosign v3_nosign "$VALID_FROM" "$VALID_TO"; pfx nosign sin-uso-firma.pfx "$PW"

# Sin clave privada (solo el certificado).
printf '%s' "$PW" > pass.txt
"$OPENSSL" pkcs12 -export -nokeys -in rsa2048.pem -passout file:pass.txt -out "$OUT/sin-clave.pfx"

# Cadena: raíz -> intermedio -> firmante; el .pfx lleva los tres.
key_rsa raiz 2048;     csr raiz 'Raíz de Prueba Seraphin'
selfsigned raiz v3_ca "$VALID_FROM" "$VALID_TO"
key_ec inter P-256;    csr inter 'Intermedia de Prueba Seraphin'
issued inter raiz v3_ca
key_rsa hoja 2048;     csr hoja 'Prueba Seraphin con cadena'
issued hoja inter v3_leaf
cat inter.pem raiz.pem > cadena.pem
pfx hoja cadena.pfx "$PW" -certfile cadena.pem

# Uso extendido (EKU) solo de servidor: se abre con aviso. Con documentSigning: sin aviso.
key_ec ekuserv P-256; csr ekuserv 'Prueba Seraphin EKU servidor'
selfsigned ekuserv v3_eku_server "$VALID_FROM" "$VALID_TO"; pfx ekuserv eku-servidor.pfx "$PW"
key_ec ekudocs P-256; csr ekudocs 'Prueba Seraphin EKU documentos'
selfsigned ekudocs v3_eku_docs "$VALID_FROM" "$VALID_TO"; pfx ekudocs eku-documentos.pfx "$PW"

# Intermedia renovada: dos intermedias con el MISMO nombre y claves distintas; el firmante lo emite
# la nueva. El .pfx lleva primero la vieja: solo AKI/SKI distingue la buena.
key_rsa intervieja 2048; csr intervieja 'Intermedia Renovada de Prueba Seraphin'
issued intervieja raiz v3_ca
key_rsa internueva 2048; csr internueva 'Intermedia Renovada de Prueba Seraphin'
issued internueva raiz v3_ca
key_rsa hojarenovada 2048; csr hojarenovada 'Prueba Seraphin con intermedia renovada'
issued hojarenovada internueva v3_leaf
cat intervieja.pem internueva.pem raiz.pem > renovada.pem
pfx hojarenovada cadena-renovada.pfx "$PW" -certfile renovada.pem

# Certificados públicos sueltos (DER, sin claves) para las pruebas unitarias de selección y cadena.
mkdir -p "$OUT/certs"
for c in raiz inter hoja nosign intervieja internueva hojarenovada; do
  "$OPENSSL" x509 -in "$c.pem" -outform DER -out "$OUT/certs/$c.der"
done

echo "Generados en $OUT"
