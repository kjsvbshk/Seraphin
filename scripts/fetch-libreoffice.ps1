# Prepara LibreOffice en vendor/libreoffice/ SIN instalarlo en el sistema:
# descarga el MSI x64 fijado (version + SHA-256) y lo extrae con una "instalacion
# administrativa" (msiexec /a); si eso exige elevacion, usa lessmsi (MIT) si se indica con
# -LessMsi <ruta a lessmsi.exe>.
#
# Uso:
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-libreoffice.ps1
#   (-MsiPath <msi> reutiliza un MSI ya descargado; se verifica igualmente su SHA-256)
#
# Resultado: vendor/libreoffice/program/soffice.com (+ soffice.exe, soffice.bin y el resto).
# vendor/libreoffice/ esta en .gitignore. Tras extraer, recorta lo que la conversion headless
# no necesita (ayuda, SDK/extensiones, Python, Java, galeria, asistentes, traducciones salvo
# es/en-US, temas de iconos) y la importacion de PDF (Poppler, GPL); conserva fuentes, readmes y
# licencias. -TrimOnly recorta una extraccion ya existente sin descargar nada. El recorte es
# idempotente.
param(
    [string]$MsiPath = '',
    [string]$LessMsi = '',
    [switch]$TrimOnly
)
$ErrorActionPreference = 'Stop'

$LoVersion = '26.8.3'
$LoSha256  = '0e6918c273eabbdbbd800ee0dacbbf130a14c13c2e4cec861b06dd59e015bf94'
$LoFull    = '26.8.3.1'   # version completa del archivo historico (mismo MSI, mismo SHA-256)
$LoUrls    = @(
    "https://download.documentfoundation.org/libreoffice/stable/$LoVersion/win/x86_64/LibreOffice_${LoVersion}_Win_x86-64.msi",
    "https://downloadarchive.documentfoundation.org/libreoffice/old/$LoFull/win/x86_64/LibreOffice_${LoFull}_Win_x86-64.msi"
)

$Root  = Split-Path -Parent $PSScriptRoot
$Dest  = Join-Path $Root 'vendor/libreoffice'
$Soffice = Join-Path $Dest 'program/soffice.com'
$Stamp = Join-Path $Dest '.version'

# Recorta $Dir (raiz de LibreOffice). Todo lo que se borra es opcional para
# `soffice --headless --convert-to pdf`; sp-office lo verifica con sus pruebas.
function Invoke-Trim([string]$Dir) {
    $keepLang = @('es', 'en-US', 'en_US')
    $rm = @()
    foreach ($d in 'help', 'sdk', 'share/gallery', 'share/wizards', 'share/config/wizard',
             'share/template/wizard', 'program/classes') {
        $rm += (Join-Path $Dir $d)
    }
    $rm += (Get-ChildItem (Join-Path $Dir 'program') -Directory -Filter 'python-core-*' -ErrorAction SilentlyContinue |
        ForEach-Object { $_.FullName })
    # Fuentes solo GPL (con excepcion de fuentes) segun LICENSE.html de LibreOffice: Culmus (*CLM*),
    # Linux Libertine G / Biolinum G; y DejaVuMathTeXGyre (licencia no documentada en LICENSE.html).
    # Se conservan las OFL/permisivas (Liberation, DejaVu, Carlito, Caladea, Noto, etc.).
    Get-ChildItem (Join-Path $Dir 'Fonts') -File -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match 'CLM|^LinLibertine|^LinBiolinum|^DejaVuMathTeXGyre' } |
        ForEach-Object { $rm += $_.FullName }
    # Diccionarios y extensiones (nlpsolver, wiki-publisher...): ninguna hace falta para convertir.
    $rm += (Join-Path $Dir 'share/extensions')
    # Python (pyuno): soffice --convert-to no lo usa.
    foreach ($f in 'python.exe', 'python3.dll', 'python313.dll', 'pyuno.pyd', 'uno.py',
                   'pythonloader.py', 'pythonloader.uno.ini', 'pythonloaderlo.dll', 'pythonscript.py') {
        $rm += (Join-Path $Dir "program/$f")
    }
    # Importacion de PDF (PDF -> Office): xpdfimport.exe es Poppler (GPL, prohibido) y
    # share/xpdfimport sus datos (poppler_data); pdfimportlo.dll y pdfimport.xcd solo sirven a
    # ese camino. Seraphin no usa LibreOffice para leer PDF.
    foreach ($f in 'program/xpdfimport.exe', 'program/pdfimportlo.dll', 'share/xpdfimport',
                   'share/registry/pdfimport.xcd') {
        $rm += (Join-Path $Dir $f)
    }
    # Volcados de fallos que pudieran haber quedado de pruebas locales (nunca se empaquetan) y el
    # programa que los sube a internet (la app no hace peticiones de red); cache de Python.
    $rm += (Get-ChildItem (Join-Path $Dir 'program') -File -Filter '*.dmp' -ErrorAction SilentlyContinue |
        ForEach-Object { $_.FullName })
    foreach ($f in 'program/minidump_upload.exe', 'program/__pycache__') {
        $rm += (Join-Path $Dir $f)
    }
    # Temas de iconos: se deja el predeterminado (colibre).
    Get-ChildItem (Join-Path $Dir 'share/config') -Filter 'images_*.zip' -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -notin 'images_colibre.zip', 'images_colibre_svg.zip' } |
        ForEach-Object { $rm += $_.FullName }
    # Traducciones de la interfaz: solo es y en-US.
    Get-ChildItem (Join-Path $Dir 'share/registry') -Filter 'Langpack-*.xcd' -ErrorAction SilentlyContinue |
        Where-Object { ($_.BaseName -replace '^Langpack-', '') -notin $keepLang } |
        ForEach-Object { $rm += $_.FullName }
    Get-ChildItem (Join-Path $Dir 'program/resource') -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -notin ($keepLang + 'common') } |
        ForEach-Object { $rm += $_.FullName }
    foreach ($path in $rm) {
        if (Test-Path $path) { Remove-Item -Recurse -Force $path }
    }
    # Comprobacion posterior: el recorte nunca debe quitar lo que la conversion necesita.
    $need = @('program/soffice.com', 'program/soffice.bin', 'program/etonyek.dll', 'program/mwaw.dll',
        'share/registry/main.xcd', 'share/filter', 'Fonts',
        'Fonts/LiberationSans-Regular.ttf', 'Fonts/Carlito-Regular.ttf', 'Fonts/Caladea-Regular.ttf',
        'Fonts/DejaVuSans.ttf', 'program/resource/es', 'share/registry/Langpack-es.xcd',
        'share/registry/Langpack-en-US.xcd', 'license.txt', 'LICENSE.html', 'readmes')
    $missing = $need | Where-Object { -not (Test-Path (Join-Path $Dir $_)) }
    if ($missing) { throw "Tras recortar faltan: $($missing -join ', ')" }
    # Y nunca debe quedar nada GPL (Poppler/xpdf) ni un volcado de fallos.
    $forbidden = @(Get-ChildItem $Dir -Recurse -Force -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match 'poppler|xpdf|pdfimport' -or $_.Extension -eq '.dmp' } |
        ForEach-Object { $_.FullName })
    if ($forbidden) { throw "Tras recortar siguen: $($forbidden -join ', ')" }
}

if ($TrimOnly) {
    if (-not (Test-Path $Soffice)) { throw "No hay LibreOffice en $Dest que recortar" }
    Invoke-Trim $Dest
    Write-Host "Recortado $Dest"
    return
}
if ((Test-Path $Soffice) -and (Test-Path $Stamp) -and ((Get-Content $Stamp -Raw).Trim() -eq $LoVersion)) {
    Invoke-Trim $Dest
    Write-Host "LibreOffice $LoVersion ya esta en $Dest"
    return
}

$Tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("libreoffice-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $Tmp | Out-Null
try {
    if ($MsiPath) {
        $Msi = (Resolve-Path $MsiPath).Path
    } else {
        $Msi = Join-Path $Tmp 'libreoffice.msi'
        $ok = $false
        foreach ($u in $LoUrls) {
            try {
                Write-Host "Descargando $u"
                Invoke-WebRequest -Uri $u -OutFile $Msi -UseBasicParsing
                $ok = $true
                break
            } catch {
                Write-Host "No disponible ($($_.Exception.Message)); probando la siguiente URL"
            }
        }
        if (-not $ok) {
            throw "No se pudo descargar LibreOffice $LoVersion de ninguna URL (el instalador estable se retira al salir una version nueva). Busca el MSI en downloadarchive.documentfoundation.org/libreoffice/old/ y pasa -MsiPath."
        }
    }
    $Actual = (Get-FileHash -Algorithm SHA256 -Path $Msi).Hash.ToLowerInvariant()
    if ($Actual -ne $LoSha256) {
        throw "SHA-256 no coincide. Esperado $LoSha256, obtenido $Actual"
    }

    $Out = Join-Path $Tmp 'x'
    New-Item -ItemType Directory -Path $Out | Out-Null
    # Instalacion administrativa: solo descomprime los archivos, no registra nada en el sistema.
    $p = Start-Process -FilePath 'msiexec.exe' -Wait -PassThru -NoNewWindow `
        -ArgumentList @('/a', "`"$Msi`"", '/qn', "TARGETDIR=`"$Out`"")
    $found = Get-ChildItem -Path $Out -Recurse -Filter 'soffice.com' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($p.ExitCode -ne 0 -or -not $found) {
        if (-not $LessMsi) {
            throw "msiexec /a fallo (codigo $($p.ExitCode)). Reintenta con -LessMsi <ruta a lessmsi.exe> (MIT)."
        }
        Write-Host "msiexec /a no sirvio; usando lessmsi"
        Remove-Item -Recurse -Force $Out
        New-Item -ItemType Directory -Path $Out | Out-Null
        & $LessMsi x $Msi "$Out\"
        if ($LASTEXITCODE -ne 0) { throw 'lessmsi fallo al extraer el MSI' }
        $found = Get-ChildItem -Path $Out -Recurse -Filter 'soffice.com' | Select-Object -First 1
        if (-not $found) { throw 'no se encontro soffice.com tras extraer' }
    }

    # <...>/program/soffice.com -> la carpeta que contiene `program` pasa a ser vendor/libreoffice.
    $Program = Split-Path -Parent $found.FullName
    $Base = Split-Path -Parent $Program
    if (Test-Path $Dest) { Remove-Item -Recurse -Force $Dest }
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Dest) | Out-Null
    Move-Item -Path $Base -Destination $Dest
    if (-not (Test-Path $Soffice)) { throw "falta $Soffice tras mover la extraccion" }
    Invoke-Trim $Dest
    Set-Content -Path $Stamp -Value $LoVersion -NoNewline
    Write-Host "LibreOffice $LoVersion extraido en $Dest"
} finally {
    Remove-Item -Recurse -Force $Tmp -ErrorAction SilentlyContinue
}
