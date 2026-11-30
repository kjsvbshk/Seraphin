# Prepara veraPDF (validador PDF/A) en vendor-dev/verapdf/, SOLO para pruebas de desarrollo.
#
#   vendor-dev/verapdf/greenfield-apps-<version>.jar   la aplicacion completa (CLI y GUI) en un jar
#   vendor-dev/verapdf/VERSION                         version, origen, hash y licencia elegida
#
# Uso:
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-verapdf.ps1
#
# Origen: el artefacto oficial org.verapdf.apps:greenfield-apps en Maven Central (publicado por el
# consorcio veraPDF). Su SHA-256 esta fijado aqui y, ademas, se comprueba que coincide con el .sha256 que
# publica Maven Central junto al jar.
#
# veraPDF se ofrece con doble licencia (GPL-3.0-or-later o MPL-2.0); lo usamos bajo MPL-2.0. NUNCA se
# incluye en el paquete ni en el instalador: vendor-dev/ esta en .gitignore y fuera de bundle.resources.
# Necesita Java 11+ ya instalado (java en el PATH o JAVA_HOME); este script no instala Java.
#
# Las pruebas lo buscan en SP_VERAPDF_JAR o en vendor-dev/verapdf/; con SP_REQUIRE_VERAPDF=1 su ausencia
# es un fallo. Se ejecuta con el monton limitado (-Xmx) y un archivo cada vez.
#
# Solo se usa al preparar el entorno de desarrollo: la aplicacion no descarga nada.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # Invoke-WebRequest es lentisimo con barra de progreso

$Version = '1.28.2'
$JarName = "greenfield-apps-$Version.jar"
$JarSha256 = '687d4d8bcfec48c9f7e931cf78ed061f1eeccfba55d4cdc000ba9b4d8aa46ce6'
$Base = "https://repo1.maven.org/maven2/org/verapdf/apps/greenfield-apps/$Version"

$Root = Split-Path -Parent $PSScriptRoot
$Dest = Join-Path $Root 'vendor-dev/verapdf'
$Jar = Join-Path $Dest $JarName
$Stamp = Join-Path $Dest '.build'
$Want = "$Version $JarSha256"

function Find-Java {
    if ($env:JAVA_HOME) {
        $j = Join-Path $env:JAVA_HOME 'bin/java.exe'
        if (Test-Path $j) { return $j }
    }
    $c = Get-Command java -ErrorAction SilentlyContinue
    if ($c) { return $c.Source }
    return $null
}

$Java = Find-Java
if (-not $Java) { throw 'No se encuentra Java (java en el PATH o JAVA_HOME): veraPDF lo necesita' }

if ((Test-Path $Jar) -and (Test-Path $Stamp) -and ((Get-Content $Stamp -Raw).Trim() -eq $Want) -and
    ((Get-FileHash -Algorithm SHA256 -Path $Jar).Hash.ToLowerInvariant() -eq $JarSha256)) {
    Write-Host "veraPDF $Version ya esta en $Dest"
    return
}

# Se descarga en una carpeta temporal nueva: a vendor-dev/ solo llega lo verificado.
$Tmp = Join-Path ([System.IO.Path]::GetTempPath()) ('verapdf-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $Tmp | Out-Null
try {
    $Sum = Join-Path $Tmp "$JarName.sha256"
    Invoke-WebRequest -Uri "$Base/$JarName.sha256" -OutFile $Sum -UseBasicParsing
    $published = ((Get-Content $Sum -Raw).Trim() -split '\s+')[0].ToLowerInvariant()
    if ($published -ne $JarSha256) {
        throw "El SHA-256 publicado para $JarName ($published) no es el fijado ($JarSha256)"
    }

    $Staged = Join-Path $Tmp $JarName
    Write-Host "Descargando $Base/$JarName"
    Invoke-WebRequest -Uri "$Base/$JarName" -OutFile $Staged -UseBasicParsing
    $actual = (Get-FileHash -Algorithm SHA256 -Path $Staged).Hash.ToLowerInvariant()
    if ($actual -ne $JarSha256) { throw "$JarName : SHA-256 $actual, esperado $JarSha256" }

    New-Item -ItemType Directory -Force -Path $Dest | Out-Null
    # Sin sello hasta terminar: un fallo a medias no debe quedar como "ya esta".
    if (Test-Path $Stamp) { Remove-Item -Force $Stamp }
    Get-ChildItem $Dest -Filter 'greenfield-apps-*.jar' | Remove-Item -Force
    Copy-Item -Force $Staged $Jar
}
finally {
    Remove-Item -Recurse -Force $Tmp -ErrorAction SilentlyContinue
}

# Monton limitado: el equipo va justo de memoria.
$Ver = & $Java -Xmx256m -cp $Jar org.verapdf.apps.GreenfieldCliWrapper --version | Out-String
if ($LASTEXITCODE -ne 0) { throw 'veraPDF --version fallo' }
if ($Ver -notmatch "veraPDF $([regex]::Escape($Version))") { throw "Version inesperada de veraPDF:`n$Ver" }

$Lines = @(
    "verapdf=$Version   (https://verapdf.org, org.verapdf.apps:greenfield-apps en Maven Central)",
    "$JarName SHA-256 $JarSha256",
    'Licencia: doble GPL-3.0-or-later / MPL-2.0; se usa bajo MPL-2.0. Solo herramienta de desarrollo: no se distribuye.'
)
[System.IO.File]::WriteAllText((Join-Path $Dest 'VERSION'), (($Lines -join "`n") + "`n"))
[System.IO.File]::WriteAllText($Stamp, $Want)
Write-Host "veraPDF $Version instalado en $Dest"
