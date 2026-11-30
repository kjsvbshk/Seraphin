# Prepara qpdf en vendor/qpdf/ con version y hashes fijados:
#   - bin/        qpdf.exe, qpdf30.dll y las tres DLL del runtime de Visual C++ que importan
#   - licenses/   licencia de qpdf y de lo que enlaza (OpenSSL, libjpeg-turbo, zlib)
#
# Uso:
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-qpdf.ps1
#
# Origen: el ZIP msvc64 oficial de https://github.com/qpdf/qpdf/releases. Su SHA-256 esta fijado aqui y,
# ademas, se comprueba que coincide con el de la lista que publica el proyecto (qpdf-<version>.sha256).
# El ZIP no trae licencias: se descargan de las etiquetas de cada proyecto, tambien con hash fijado.
# El script falla si algo de bin/ importa una DLL que no venga en la carpeta ni sea de Windows.
#
# Solo se usa al preparar vendor/: la aplicacion no descarga nada.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # Invoke-WebRequest es lentisimo con barra de progreso

$Version   = '12.4.2'
$ZipName   = "qpdf-$Version-msvc64.zip"
$ZipSha256 = 'db87077e683630c1217e0e8f9a20a9749d952ab676e881c3689187763a5de25d'
$Release   = "https://github.com/qpdf/qpdf/releases/download/v$Version"

# Del ZIP solo viaja esto. Las tres ultimas son el runtime de Visual C++ (archivos redistribuibles de
# Visual Studio, sin modificar): qpdf oficial lo enlaza en dinamico.
$Binaries = 'qpdf.exe', 'qpdf30.dll', 'msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll'

# Versiones que el ZIP oficial enlaza estaticamente en qpdf30.dll (comprobadas en el binario).
$OpenSsl = '3.6.4'
$LibJpeg = '3.2.0'
$Zlib    = '1.3.2'

$Raw = 'https://raw.githubusercontent.com'
$Licenses = @(
    @{ Url = "$Raw/qpdf/qpdf/v$Version/LICENSE.txt"; Out = 'qpdf-LICENSE.txt'
       Sha256 = 'cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30' }
    @{ Url = "$Raw/qpdf/qpdf/v$Version/NOTICE.md"; Out = 'qpdf-NOTICE.md'
       Sha256 = 'b207f65a9e5491195ded63b2941199b19a4d30148871f2742c88eae7bfc513a6' }
    @{ Url = "$Raw/openssl/openssl/openssl-$OpenSsl/LICENSE.txt"; Out = 'openssl-LICENSE.txt'
       Sha256 = '7d5450cb2d142651b8afa315b5f238efc805dad827d91ba367d8516bc9d49e7a' }
    @{ Url = "$Raw/libjpeg-turbo/libjpeg-turbo/$LibJpeg/LICENSE.md"; Out = 'libjpeg-turbo-LICENSE.md'
       Sha256 = 'ba6bceebcba0fdd35488477c2cca8c4632ce82c74dbfbc87d886ce6fc4433579' }
    @{ Url = "$Raw/libjpeg-turbo/libjpeg-turbo/$LibJpeg/README.ijg"; Out = 'libjpeg-turbo-README.ijg'
       Sha256 = '75815e3bf6484201a3c3d17a1bbf10f2e8e3237f84df10a2357ea896db2a81d6' }
    @{ Url = "$Raw/madler/zlib/v$Zlib/LICENSE"; Out = 'zlib-LICENSE.txt'
       Sha256 = 'e32ff4e00d9d94930537635291da39e7e612703334bf6fde8c7f1686fe8a45a2' }
)
$MsvcNotice = @(
    'msvcp140.dll, vcruntime140.dll, vcruntime140_1.dll',
    'Microsoft Visual C++ Runtime. (c) Microsoft Corporation.',
    'Redistributed unmodified, as shipped in the official qpdf archive, as "Distributable Code" of',
    'Visual Studio (folder VC\Redist), subject to the Microsoft Software License Terms for Visual Studio:',
    'https://learn.microsoft.com/visualstudio/releases/2022/redistribution'
) -join "`n"

$Root = Split-Path -Parent $PSScriptRoot
$Dest = Join-Path $Root 'vendor/qpdf'

# dumpbin.exe de Visual Studio / Build Tools (via vswhere), o $null.
function Find-Dumpbin {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path $vswhere)) { return $null }
    $found = & $vswhere -latest -products '*' -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' | Select-Object -First 1
    if ($found) { return $found } else { return $null }
}

function Get-Verified([string]$Url, [string]$OutFile, [string]$Sha256) {
    Write-Host "Descargando $Url"
    Invoke-WebRequest -Uri $Url -OutFile $OutFile -UseBasicParsing
    $actual = (Get-FileHash -Algorithm SHA256 -Path $OutFile).Hash.ToLowerInvariant()
    if ($actual -ne $Sha256) { throw "$Url : SHA-256 $actual, esperado $Sha256" }
}

# Cada DLL importada viene en la carpeta o es de Windows. El runtime de Visual C++ NO cuenta como de
# Windows: que este en System32 de este equipo no significa que este en el del usuario.
function Assert-SelfContained([string]$Dumpbin, [string]$Bin) {
    $shipped = @(Get-ChildItem $Bin -File | ForEach-Object { $_.Name.ToLowerInvariant() })
    foreach ($file in $shipped) {
        $deps = & $Dumpbin /dependents (Join-Path $Bin $file)
        if ($LASTEXITCODE -ne 0) { throw "dumpbin fallo con $file" }
        $dlls = @($deps | ForEach-Object { if ($_ -match '^\s+(\S+\.dll)\s*$') { $Matches[1] } })
        if ($dlls.Count -eq 0) { throw "dumpbin no listo ninguna DLL de $file : revisa la salida" }
        foreach ($d in $dlls) {
            if ($shipped -contains $d.ToLowerInvariant()) { continue }
            if ($d -match '(?i)vcruntime|msvcp|concrt|vcomp|libcurl|winhttp|wininet') {
                throw "$file importa $d, que no viene en la carpeta"
            }
            if ($d -notmatch '(?i)^api-ms-win-' -and -not (Test-Path (Join-Path $env:SystemRoot "System32/$d"))) {
                throw "$file importa $d, que no es de Windows ni viene en la carpeta"
            }
        }
        Write-Host "Dependencias de $file : $($dlls -join ', ')"
    }
}

$Want = "$Version $ZipSha256 $($Binaries -join ',') " +
        (($Licenses | ForEach-Object { $_.Sha256.Substring(0, 12) }) -join ',')
$Stamp = Join-Path $Dest '.build'
$Expected = @($Binaries | ForEach-Object { "bin/$_" }) + @($Licenses | ForEach-Object { "licenses/$($_.Out)" }) +
            'licenses/msvc-runtime.txt'
if (((@($Expected | Where-Object { -not (Test-Path (Join-Path $Dest $_)) })).Count -eq 0) -and
    (Test-Path $Stamp) -and ((Get-Content $Stamp -Raw).Trim() -eq $Want)) {
    Write-Host "qpdf ya esta en $Dest"
    return
}

$Dumpbin = Find-Dumpbin
if (-not $Dumpbin) { throw 'dumpbin no encontrado (instala VS Build Tools): hace falta para verificar qpdf' }

# Todo se descarga y extrae en una carpeta temporal nueva: a vendor/ solo llega lo verificado.
$Tmp = Join-Path ([System.IO.Path]::GetTempPath()) ('qpdf-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $Tmp | Out-Null
try {
    $Sums = Join-Path $Tmp "qpdf-$Version.sha256"
    Invoke-WebRequest -Uri "$Release/qpdf-$Version.sha256" -OutFile $Sums -UseBasicParsing
    $published = @(Get-Content $Sums | ForEach-Object {
        if ($_ -match "^([0-9a-f]{64})\s+\*?$([regex]::Escape($ZipName))\s*$") { $Matches[1] }
    })
    if ($published.Count -ne 1 -or $published[0] -ne $ZipSha256) {
        throw "El SHA-256 publicado para $ZipName ($($published -join ', ')) no es el fijado ($ZipSha256)"
    }

    $Zip = Join-Path $Tmp $ZipName
    Get-Verified "$Release/$ZipName" $Zip $ZipSha256

    $Lic = Join-Path $Tmp 'licenses'
    New-Item -ItemType Directory -Path $Lic | Out-Null
    foreach ($f in $Licenses) { Get-Verified $f.Url (Join-Path $Lic $f.Out) $f.Sha256 }

    $Out = Join-Path $Tmp 'x'
    New-Item -ItemType Directory -Path $Out | Out-Null
    & (Join-Path $env:SystemRoot 'System32\tar.exe') -xf $Zip -C $Out
    if ($LASTEXITCODE -ne 0) { throw 'tar fallo al extraer el paquete' }
    $Src = Join-Path $Out "qpdf-$Version-msvc64/bin"

    $Staged = Join-Path $Tmp 'bin'
    New-Item -ItemType Directory -Path $Staged | Out-Null
    foreach ($n in $Binaries) { Copy-Item -Path (Join-Path $Src $n) -Destination $Staged }
    Assert-SelfContained $Dumpbin $Staged

    New-Item -ItemType Directory -Force -Path $Dest | Out-Null
    # Sin sello hasta terminar: un fallo a medias no debe quedar como "ya esta".
    if (Test-Path $Stamp) { Remove-Item -Force $Stamp }
    foreach ($d in 'bin', 'licenses') {
        $p = Join-Path $Dest $d
        if (Test-Path $p) { Remove-Item -Recurse -Force $p }
        New-Item -ItemType Directory -Force -Path $p | Out-Null
    }
    Copy-Item -Force (Join-Path $Staged '*') (Join-Path $Dest 'bin')
    Copy-Item -Force (Join-Path $Lic '*') (Join-Path $Dest 'licenses')
    [System.IO.File]::WriteAllText((Join-Path $Dest 'licenses/msvc-runtime.txt'), "$MsvcNotice`n")
}
finally {
    Remove-Item -Recurse -Force $Tmp -ErrorAction SilentlyContinue
}

$Ver = & (Join-Path $Dest 'bin/qpdf.exe') --version | Out-String
if ($LASTEXITCODE -ne 0) { throw 'qpdf --version fallo' }
if ($Ver -notmatch "qpdf version $([regex]::Escape($Version))\s") { throw "Version inesperada de qpdf:`n$Ver" }

$Lines = @(
    "qpdf=$Version   (https://github.com/qpdf/qpdf, Apache-2.0; $ZipName SHA-256 $ZipSha256)",
    "openssl=$OpenSsl   (Apache-2.0, enlazado en qpdf30.dll)",
    "libjpeg-turbo=$LibJpeg   (IJG y BSD-3-Clause, enlazado en qpdf30.dll)",
    "zlib=$Zlib   (Zlib, enlazado en qpdf30.dll)",
    'Runtime de Visual C++ (msvcp140, vcruntime140, vcruntime140_1): redistribuible de Microsoft.'
)
[System.IO.File]::WriteAllText((Join-Path $Dest 'VERSION'), (($Lines -join "`n") + "`n"))
[System.IO.File]::WriteAllText($Stamp, $Want)
Write-Host "qpdf $Version instalado en $Dest"
