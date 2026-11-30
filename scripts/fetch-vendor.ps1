# Prepara las dependencias binarias de terceros en vendor/ con versiones fijadas:
#   - vendor/pdfium/   PDFium (bblanchon/pdfium-binaries, tag + SHA-256 fijados)  [descarga]
#   - vendor/libheif/  libheif + libde265 (LGPL, solo como DLL aparte)            [compila con vcpkg]
#
# Uso:
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-vendor.ps1 -VcpkgRoot <ruta a vcpkg>
#   (-SkipPdfium / -SkipLibheif omiten una parte; sin -VcpkgRoot solo se prepara PDFium)
#
# -VcpkgRoot debe ser un checkout de https://github.com/microsoft/vcpkg en el commit $VcpkgCommit
# (git clone https://github.com/microsoft/vcpkg <ruta>; git -C <ruta> checkout <commit>).
# Licencias: se compila libheif SIN encoders (nada de x265/GPL, ni de ningun otro codec de
# codificacion): solo el decodificador HEVC libde265. El script falla si el resultado no es
# exactamente heif.dll + libde265.dll o si menciona x265.
# El tag de PDFium debe corresponder a la feature `pdfium_NNNN` de pdfium-render (crates/sp-pdf/Cargo.toml).
param(
    [string]$VcpkgRoot = '',
    [switch]$SkipPdfium,
    [switch]$SkipLibheif
)
$ErrorActionPreference = 'Stop'

$PdfiumTag    = 'chromium/8125'
$PdfiumSha256 = '9a964261760cff52570aabf038ab346d3a5034dd8b30d0d5fe8861235d356b8b'

$VcpkgCommit  = 'ba33ef1a2fb3c6519e819cd767bb8fd1677f1323'
$Triplet      = 'x64-windows-seraphin'                 # overlay: DLL dinamicas + CRT estatica (scripts/vcpkg-triplets)
$HeifSpec     = "libheif[core,libde265]:$Triplet"      # core = sin x265/aom/kvazaar/x264 (encoders)
$HeifDlls     = @('heif.dll', 'libde265.dll')

$Root = Split-Path -Parent $PSScriptRoot

# Vacia `bin/` y `licenses/` de un destino para no dejar archivos de versiones anteriores.
function Reset-VendorDirs([string]$Dest) {
    foreach ($d in 'bin', 'licenses') {
        $p = Join-Path $Dest $d
        if (Test-Path $p) { Remove-Item -Recurse -Force $p }
        New-Item -ItemType Directory -Force -Path $p | Out-Null
    }
}

# dumpbin.exe de Visual Studio / Build Tools (via vswhere), o $null.
function Find-Dumpbin {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path $vswhere)) { return $null }
    $found = & $vswhere -latest -products '*' -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' | Select-Object -First 1
    if ($found) { return $found } else { return $null }
}

function Install-Pdfium {
    $Dest  = Join-Path $Root 'vendor/pdfium'
    $Dll   = Join-Path $Dest 'bin/pdfium.dll'
    $Stamp = Join-Path $Dest '.tag'

    if ((Test-Path $Dll) -and (Test-Path $Stamp) -and ((Get-Content $Stamp -Raw).Trim() -eq $PdfiumTag)) {
        Write-Host "PDFium $PdfiumTag ya esta en $Dest"
        return
    }

    $Url = "https://github.com/bblanchon/pdfium-binaries/releases/download/$($PdfiumTag.Replace('/', '%2F'))/pdfium-win-x64.tgz"
    $Tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("pdfium-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $Tmp | Out-Null
    try {
        $Tgz = Join-Path $Tmp 'pdfium-win-x64.tgz'
        Write-Host "Descargando $Url"
        Invoke-WebRequest -Uri $Url -OutFile $Tgz -UseBasicParsing

        $Actual = (Get-FileHash -Algorithm SHA256 -Path $Tgz).Hash.ToLowerInvariant()
        if ($Actual -ne $PdfiumSha256) {
            throw "SHA-256 no coincide. Esperado $PdfiumSha256, obtenido $Actual"
        }

        $Out = Join-Path $Tmp 'x'
        New-Item -ItemType Directory -Path $Out | Out-Null
        & (Join-Path $env:SystemRoot 'System32\tar.exe') -xzf $Tgz -C $Out
        if ($LASTEXITCODE -ne 0) { throw 'tar fallo al extraer el paquete' }

        New-Item -ItemType Directory -Force -Path $Dest | Out-Null
        # Sin sello hasta terminar: un fallo a medias no debe quedar como "ya esta".
        Remove-Item -Force $Stamp -ErrorAction SilentlyContinue
        Reset-VendorDirs $Dest
        Copy-Item -Recurse -Force (Join-Path $Out 'bin/*') (Join-Path $Dest 'bin')
        Copy-Item -Recurse -Force (Join-Path $Out 'licenses/*') (Join-Path $Dest 'licenses')
        Copy-Item -Force (Join-Path $Out 'LICENSE') $Dest
        Copy-Item -Force (Join-Path $Out 'VERSION') $Dest
        Set-Content -Path $Stamp -Value $PdfiumTag -NoNewline
        Write-Host "PDFium $PdfiumTag instalado en $Dest"
    }
    finally {
        Remove-Item -Recurse -Force $Tmp -ErrorAction SilentlyContinue
    }
}

function Install-Libheif {
    if (-not $VcpkgRoot) {
        Write-Host 'libheif: omitido (indica -VcpkgRoot <checkout de vcpkg> para compilarlo)'
        return
    }
    $Vcpkg = Resolve-Path $VcpkgRoot
    $Dest  = Join-Path $Root 'vendor/libheif'
    $Stamp = Join-Path $Dest '.build'
    $Want  = "$VcpkgCommit $HeifSpec crt-static"

    if (((@($HeifDlls | Where-Object { -not (Test-Path (Join-Path $Dest "bin/$_")) })).Count -eq 0) -and
        (Test-Path $Stamp) -and ((Get-Content $Stamp -Raw).Trim() -eq $Want)) {
        Write-Host "libheif ya esta en $Dest"
        return
    }

    $Head = (& git -C $Vcpkg rev-parse HEAD).Trim()
    if ($Head -ne $VcpkgCommit) {
        throw "vcpkg esta en $Head; debe estar en $VcpkgCommit (git -C '$Vcpkg' checkout $VcpkgCommit)"
    }
    $Exe = Join-Path $Vcpkg 'vcpkg.exe'
    if (-not (Test-Path $Exe)) {
        & (Join-Path $Vcpkg 'bootstrap-vcpkg.bat') -disableMetrics
        if ($LASTEXITCODE -ne 0) { throw 'bootstrap de vcpkg fallo' }
    }

    $env:VCPKG_DISABLE_METRICS = '1'
    $InstallRoot = Join-Path $Root 'target/vcpkg-libheif'
    $Overlay = Join-Path $PSScriptRoot 'vcpkg-triplets'
    & $Exe install $HeifSpec --overlay-triplets="$Overlay" --x-install-root="$InstallRoot" --no-print-usage
    if ($LASTEXITCODE -ne 0) { throw 'vcpkg install fallo' }

    $TripletDir = Join-Path $InstallRoot $Triplet
    $Built = @(Get-ChildItem (Join-Path $TripletDir 'bin') -Filter *.dll | ForEach-Object Name | Sort-Object)
    $Expect = @($HeifDlls | Sort-Object)
    if (($Built -join ',') -ne ($Expect -join ',')) {
        throw "DLL inesperadas: $($Built -join ', ') (esperadas: $($Expect -join ', ')). Revisa que no entre ningun codec extra."
    }
    foreach ($n in $Built) {
        $bytes = [System.IO.File]::ReadAllBytes((Join-Path $TripletDir "bin/$n"))
        $text  = [System.Text.Encoding]::ASCII.GetString($bytes)
        if ($text -match '(?i)x265|kvazaar|x264') { throw "$n menciona un encoder (GPL): abortado" }
    }

    # Sin VC++ Redistributable: ninguna DLL puede importar el CRT dinamico (VCRUNTIME*/MSVCP*/api-ms-win-crt-*).
    $Dumpbin = Find-Dumpbin
    if ($Dumpbin) {
        foreach ($n in $Built) {
            $deps = & $Dumpbin /dependents (Join-Path $TripletDir "bin/$n") | Out-String
            if ($deps -match '(?i)vcruntime|msvcp|api-ms-win-crt|ucrtbase') { throw "$n importa el CRT dinamico:`n$deps" }
        }
    } else {
        Write-Warning 'dumpbin no encontrado (instala VS Build Tools): no se verifico la ausencia del CRT dinamico'
    }

    New-Item -ItemType Directory -Force -Path $Dest | Out-Null
    Remove-Item -Force $Stamp -ErrorAction SilentlyContinue
    Reset-VendorDirs $Dest
    foreach ($n in $Built) { Copy-Item -Force (Join-Path $TripletDir "bin/$n") (Join-Path $Dest 'bin') }
    Copy-Item -Force (Join-Path $TripletDir 'share/libheif/copyright')  (Join-Path $Dest 'licenses/libheif-LGPL-3.0.txt')
    Copy-Item -Force (Join-Path $TripletDir 'share/libde265/copyright') (Join-Path $Dest 'licenses/libde265-LGPL-3.0.txt')
    Set-Content -Path $Stamp -Value $Want -NoNewline
    $HeifVer = (Get-Content (Join-Path $Vcpkg 'ports/libheif/vcpkg.json') -Raw | ConvertFrom-Json).version
    $DeVer   = (Get-Content (Join-Path $Vcpkg 'ports/libde265/vcpkg.json') -Raw | ConvertFrom-Json).version
    @(
        "libheif=$HeifVer   (https://github.com/strukturag/libheif, LGPL-3.0-only)",
        "libde265=$DeVer   (https://github.com/strukturag/libde265, LGPL-3.0)",
        "vcpkg=$VcpkgCommit   spec=$HeifSpec",
        'Sin encoders: ni x265 ni ningun componente GPL. Solo decodificacion.'
    ) | Set-Content -Path (Join-Path $Dest 'VERSION')
    Write-Host "libheif $HeifVer + libde265 $DeVer instalados en $Dest"
}

if (-not $SkipPdfium)  { Install-Pdfium }
if (-not $SkipLibheif) { Install-Libheif }
