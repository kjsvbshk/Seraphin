# Prepara el OCR en vendor/tesseract/ con versiones y hashes fijados:
#   - bin/tesseract.exe   Tesseract + Leptonica, un solo .exe estatico (CRT incluido)   [compila con vcpkg]
#   - tessdata/           modelos tessdata_fast (eng, spa, osd) y pdf.ttf               [descarga verificada]
#   - licenses/           licencia de cada componente que viaja en el paquete
#
# Uso:
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-tesseract.ps1 -VcpkgRoot <ruta a vcpkg>
#
# -VcpkgRoot debe ser un checkout de https://github.com/microsoft/vcpkg en el commit $VcpkgCommit
# (el mismo que usa scripts/fetch-vendor.ps1).
#
# El puerto de Tesseract se usa a traves de un overlay generado en target/ (copia del puerto del
# commit fijado) con dos cambios:
#   - leptonica sin sus features por defecto (gif, openjpeg, webp): el puerto original las pide aunque
#     en la linea de comandos se indique leptonica[core];
#   - GRAPHICS_DISABLED=ON (sin ScrollView, el visor de depuracion que habla por sockets) y
#     OPENMP_BUILD=OFF (sin vcomp140.dll).
# El script falla si el resultado incluye cualquier puerto fuera de $Ports (en particular curl o
# libarchive, que el puerto activa por defecto) o si el .exe importa algo que no sea de Windows.
param(
    [Parameter(Mandatory = $true)]
    [string]$VcpkgRoot
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # Invoke-WebRequest es lentisimo con barra de progreso

$VcpkgCommit = 'ba33ef1a2fb3c6519e819cd767bb8fd1677f1323'
$Triplet     = 'x64-windows-static'
$Specs       = @("tesseract[core]:$Triplet", "leptonica[core]:$Triplet", "tiff[core]:$Triplet")
# Puertos que acaban enlazados en el .exe (exactamente estos) y nombre de su archivo de licencia.
$Ports       = @('leptonica', 'libjpeg-turbo', 'libpng', 'tesseract', 'tiff', 'zlib')
$Versions    = @{ tesseract = '5.5.4'; leptonica = '1.87.0' }

$TessdataTag = '4.1.0'
$FastUrl     = "https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/$TessdataTag"
$TessUrl     = "https://raw.githubusercontent.com/tesseract-ocr/tesseract/$($Versions.tesseract)"
# Blob = SHA-1 de blob de git (el que publica el arbol de la etiqueta en GitHub).
$Bundled = 'eng', 'spa', 'osd'
$Models  = @{
    eng = @{ Size = 4113088;  Blob = 'bbef4675053b5b468cdb477053e28b1c698ba08e'; Sha256 = '7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2' }
    spa = @{ Size = 2294433;  Blob = '72e901f13ca52cfe34cf239a368b9ed3c0ddaf26'; Sha256 = '6f2e04d02774a18f01bed44b1111f2cd7f3ba7ac9dc4373cd3f898a40ea6b464' }
    osd = @{ Size = 10562727; Blob = '527457ca8f8fe1fda7c2f88bce3c0e4be12be9d0'; Sha256 = '9cf5d576fcc47564f11265841e5ca839001e7e6f38ff7f7aacf46d15a96b00ff' }
}
$Downloads = @(
    foreach ($n in $Bundled) {
        @{ Url = "$FastUrl/$n.traineddata"; Out = "tessdata/$n.traineddata" } + $Models[$n]
    }
    @{ Url = "$TessUrl/tessdata/pdf.ttf"; Out = 'tessdata/pdf.ttf'; Size = 572
       Blob = 'd1472b20ef1aebbf5e11573867e9ac13873681b9'
       Sha256 = 'c7845420925a23d88ed830a63957b8af85a66a8daf8d9fc90e843673b2ef1a59' }
    @{ Url = "$FastUrl/LICENSE"; Out = 'licenses/tessdata_fast.txt'; Size = 11358
       Blob = 'd645695673349e3947e8e5ae42332d0ac3164cd7'
       Sha256 = 'cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30' }
)

$Root = Split-Path -Parent $PSScriptRoot
$Dest = Join-Path $Root 'vendor/tesseract'

# dumpbin.exe de Visual Studio / Build Tools (via vswhere), o $null.
function Find-Dumpbin {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path $vswhere)) { return $null }
    $found = & $vswhere -latest -products '*' -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' | Select-Object -First 1
    if ($found) { return $found } else { return $null }
}

# Lanza si el archivo no tiene el tamano, el SHA-256 y el SHA-1 de blob de git esperados.
function Assert-Download([string]$Path, [hashtable]$Want) {
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -ne $Want.Size) { throw "$($Want.Url): tamano $($bytes.Length), esperado $($Want.Size)" }
    $sha256 = (Get-FileHash -Algorithm SHA256 -Path $Path).Hash.ToLowerInvariant()
    if ($sha256 -ne $Want.Sha256) { throw "$($Want.Url): SHA-256 $sha256, esperado $($Want.Sha256)" }
    $sha1 = [System.Security.Cryptography.SHA1]::Create()
    try {
        $head = [System.Text.Encoding]::ASCII.GetBytes("blob $($bytes.Length)`0")
        $null = $sha1.TransformBlock($head, 0, $head.Length, $null, 0)
        $null = $sha1.TransformFinalBlock($bytes, 0, $bytes.Length)
        $blob = -join ($sha1.Hash | ForEach-Object { $_.ToString('x2') })
    }
    finally { $sha1.Dispose() }
    if ($blob -ne $Want.Blob) { throw "$($Want.Url): blob $blob, esperado $($Want.Blob)" }
}

# Copia el puerto `tesseract` del commit fijado a target/ y le aplica los dos cambios de la cabecera.
function New-TesseractOverlay([string]$Vcpkg) {
    $Overlay = Join-Path $Root 'target/vcpkg-tesseract-overlay'
    $Port = Join-Path $Overlay 'tesseract'
    if (Test-Path $Overlay) { Remove-Item -Recurse -Force $Overlay }
    New-Item -ItemType Directory -Force -Path $Port | Out-Null
    Copy-Item -Path (Join-Path $Vcpkg 'ports/tesseract/*') -Destination $Port
    $Utf8 = New-Object System.Text.UTF8Encoding($false)

    $edits = @(
        @{ File = 'vcpkg.json';     From = '(?m)^(\s*)"leptonica",'
           To = '$1{ "name": "leptonica", "default-features": false },' },
        @{ File = 'portfile.cmake'; From = '(?m)^(\s*)-DUSE_SYSTEM_ICU=True'
           To = "`$1-DUSE_SYSTEM_ICU=True`n`$1-DGRAPHICS_DISABLED=ON`n`$1-DOPENMP_BUILD=OFF" }
    )
    foreach ($e in $edits) {
        $path = Join-Path $Port $e.File
        $text = [System.IO.File]::ReadAllText($path)
        if (-not [regex]::IsMatch($text, $e.From)) { throw "El puerto tesseract cambio: no se pudo editar $($e.File)" }
        [System.IO.File]::WriteAllText($path, [regex]::Replace($text, $e.From, $e.To), $Utf8)
    }
    return $Overlay
}

$Want = "$VcpkgCommit $($Specs -join ' ') overlay=nographics,noopenmp tessdata_fast=$TessdataTag " +
        (($Downloads | ForEach-Object { $_.Sha256.Substring(0, 12) }) -join ',')
$Stamp = Join-Path $Dest '.build'
$Expected = @('bin/tesseract.exe') + @($Downloads | ForEach-Object { $_.Out })
if (((@($Expected | Where-Object { -not (Test-Path (Join-Path $Dest $_)) })).Count -eq 0) -and
    (Test-Path $Stamp) -and ((Get-Content $Stamp -Raw).Trim() -eq $Want)) {
    Write-Host "Tesseract ya esta en $Dest"
    return
}

$Vcpkg = (Resolve-Path $VcpkgRoot).Path
$Head = (& git -C $Vcpkg rev-parse HEAD).Trim()
if ($Head -ne $VcpkgCommit) {
    throw "vcpkg esta en $Head; debe estar en $VcpkgCommit (git -C '$Vcpkg' checkout $VcpkgCommit)"
}
foreach ($p in $Versions.Keys) {
    $v = (Get-Content (Join-Path $Vcpkg "ports/$p/vcpkg.json") -Raw | ConvertFrom-Json).version
    if ($v -ne $Versions[$p]) { throw "El puerto $p es $v; se esperaba $($Versions[$p])" }
}
$Dumpbin = Find-Dumpbin
if (-not $Dumpbin) { throw 'dumpbin no encontrado (instala VS Build Tools): hace falta para verificar tesseract.exe' }

$Exe = Join-Path $Vcpkg 'vcpkg.exe'
if (-not (Test-Path $Exe)) {
    & (Join-Path $Vcpkg 'bootstrap-vcpkg.bat') -disableMetrics
    if ($LASTEXITCODE -ne 0) { throw 'bootstrap de vcpkg fallo' }
}

$env:VCPKG_DISABLE_METRICS = '1'
$InstallRoot = Join-Path $Root 'target/vcpkg-tesseract'
$Overlay = New-TesseractOverlay $Vcpkg
& $Exe install @Specs --overlay-ports="$Overlay" --x-install-root="$InstallRoot" --clean-buildtrees-after-build --clean-packages-after-build --no-print-usage
if ($LASTEXITCODE -ne 0) { throw 'vcpkg install fallo' }

# Puertos instalados para el triplete (sin las features ni los ayudantes de compilacion del host).
$Listed = & $Exe list --x-install-root="$InstallRoot"
if ($LASTEXITCODE -ne 0) { throw 'vcpkg list fallo' }
$Installed = @($Listed | ForEach-Object { if ($_ -match "^([a-z0-9-]+)(\[[^\]]+\])?:$Triplet\s") { $Matches[1] } } | Sort-Object -Unique)
if (($Installed -join ',') -ne (($Ports | Sort-Object) -join ',')) {
    throw "Puertos inesperados: $($Installed -join ', ') (esperados: $($Ports -join ', '))"
}

$TripletDir = Join-Path $InstallRoot $Triplet
$Built = Join-Path $TripletDir 'tools/tesseract/tesseract.exe'
$Extra = @(Get-ChildItem (Split-Path -Parent $Built) -Filter *.dll)
if ($Extra.Count -gt 0) { throw "tesseract.exe no es autonomo: hay DLL junto a el ($($Extra.Name -join ', '))" }

# Solo DLL de Windows: nada de CRT dinamico (sin VC++ Redistributable), OpenMP ni red.
$deps = & $Dumpbin /dependents $Built
if ($LASTEXITCODE -ne 0) { throw 'dumpbin fallo' }
$Dlls = @($deps | ForEach-Object { if ($_ -match '^\s+(\S+\.dll)\s*$') { $Matches[1] } })
if ($Dlls.Count -eq 0) { throw 'dumpbin no listo ninguna DLL: revisa la salida' }
foreach ($d in $Dlls) {
    if ($d -match '(?i)vcruntime|msvcp|vcomp|ucrtbase|api-ms-win-crt|libcurl|winhttp|wininet') {
        throw "tesseract.exe importa $d (no permitido)"
    }
    if ($d -notmatch '(?i)^api-ms-win-' -and -not (Test-Path (Join-Path $env:SystemRoot "System32/$d"))) {
        throw "tesseract.exe importa $d, que no es de Windows"
    }
}
Write-Host "Dependencias de tesseract.exe: $($Dlls -join ', ')"

# Descarga a una carpeta temporal nueva: a vendor/ solo llega lo verificado.
$Tmp = Join-Path ([System.IO.Path]::GetTempPath()) ('tessdata-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $Tmp | Out-Null
try {
    foreach ($f in $Downloads) {
        $out = Join-Path $Tmp (Split-Path -Leaf $f.Out)
        Write-Host "Descargando $($f.Url)"
        Invoke-WebRequest -Uri $f.Url -OutFile $out -UseBasicParsing
        Assert-Download $out $f
    }

    New-Item -ItemType Directory -Force -Path $Dest | Out-Null
    # Sin sello hasta terminar: un fallo a medias no debe quedar como "ya esta".
    if (Test-Path $Stamp) { Remove-Item -Force $Stamp }
    foreach ($d in 'bin', 'tessdata', 'licenses') {
        $p = Join-Path $Dest $d
        if (Test-Path $p) { Remove-Item -Recurse -Force $p }
        New-Item -ItemType Directory -Force -Path $p | Out-Null
    }
    Copy-Item -Force $Built (Join-Path $Dest 'bin')
    foreach ($f in $Downloads) {
        Copy-Item -Force (Join-Path $Tmp (Split-Path -Leaf $f.Out)) (Join-Path $Dest $f.Out)
    }
    foreach ($p in $Ports) {
        Copy-Item -Force (Join-Path $TripletDir "share/$p/copyright") (Join-Path $Dest "licenses/$p.txt")
    }
}
finally {
    Remove-Item -Recurse -Force $Tmp -ErrorAction SilentlyContinue
}

$Ver = & (Join-Path $Dest 'bin/tesseract.exe') --version | Out-String
if ($LASTEXITCODE -ne 0) { throw 'tesseract --version fallo' }
if ($Ver -notmatch "tesseract (v)?$([regex]::Escape($Versions.tesseract))" -or
    $Ver -notmatch "leptonica-$([regex]::Escape($Versions.leptonica))" -or
    $Ver -match '(?i)libcurl|libarchive') {
    throw "Version inesperada de tesseract:`n$Ver"
}

$PortLines = foreach ($p in $Ports) {
    $j = Get-Content (Join-Path $Vcpkg "ports/$p/vcpkg.json") -Raw | ConvertFrom-Json
    $v = @($j.version, $j.'version-semver', $j.'version-string', $j.'version-date' | Where-Object { $_ })[0]
    "$p=$v"
}
$Lines = @($PortLines) + @(
    "tessdata_fast=$TessdataTag ($($Bundled -join ', '); Apache-2.0)",
    "pdf.ttf=tesseract $($Versions.tesseract) (Apache-2.0)",
    "vcpkg=$VcpkgCommit   triplet=$Triplet",
    'Sin curl, libarchive, gif, openjpeg ni webp; sin ScrollView ni OpenMP.'
)
[System.IO.File]::WriteAllText((Join-Path $Dest 'VERSION'), (($Lines -join "`n") + "`n"))
[System.IO.File]::WriteAllText($Stamp, $Want)
Write-Host "Tesseract $($Versions.tesseract) instalado en $Dest"
