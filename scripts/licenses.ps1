# Regenera las secciones generadas de THIRD_PARTY_LICENSES.md (crates de Rust y paquetes JS de
# produccion). Las secciones escritas a mano (fuentes, PDFium, libheif...) no se tocan: las
# generadas viven entre marcadores <!-- BEGIN GENERATED: x --> / <!-- END GENERATED: x -->.
#
# Requisitos: cargo-about (cargo install cargo-about --locked) y pnpm. Falla si una dependencia
# de Rust tiene una licencia fuera de la lista de about.toml (en particular GPL/AGPL).
#
# Uso: powershell -ExecutionPolicy Bypass -File scripts/licenses.ps1 [-CargoAbout <ruta a cargo-about.exe>]
param([string]$CargoAbout = 'cargo-about')
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$File = Join-Path $Root 'THIRD_PARTY_LICENSES.md'
Push-Location $Root
try {
    # --- Rust ---
    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ('about-' + [guid]::NewGuid().ToString('N') + '.md')
    & $CargoAbout generate --config about.toml --manifest-path app/src-tauri/Cargo.toml --fail -o $tmp about.hbs
    if ($LASTEXITCODE -ne 0) { throw 'cargo-about fallo (licencia no aceptada?)' }
    $rust = [System.IO.File]::ReadAllText($tmp)
    Remove-Item -Force $tmp
    if ($rust -match '(?m)^### .*(GPL|AGPL)') { throw 'Aparece una licencia GPL/AGPL entre las dependencias de Rust' }

    # --- JS (solo produccion) ---
    $json = & pnpm -C app licenses list --prod --json | Out-String
    if ($LASTEXITCODE -ne 0) { throw 'pnpm licenses fallo' }
    $groups = $json | ConvertFrom-Json
    $rows = @()
    foreach ($prop in $groups.PSObject.Properties) {
        if ($prop.Name -match '(?i)GPL') { throw "Licencia no permitida en JS: $($prop.Name)" }
        foreach ($p in $prop.Value) {
            $origin = if ($p.homepage) { $p.homepage } else { "" }
            $rows += "| $($p.name) | $($p.versions -join ', ') | $($prop.Name) | $origin |"
        }
    }
    $js = "| Paquete | Version | Licencia | Origen |`n|---|---|---|---|`n" + (($rows | Sort-Object) -join "`n") + "`n"

    function Set-Generated([string]$Text, [string]$Name, [string]$Body) {
        $begin = "<!-- BEGIN GENERATED: $Name -->"
        $end   = "<!-- END GENERATED: $Name -->"
        $block = "$begin`n$($Body.TrimEnd())`n$end"
        $re = [regex]::new([regex]::Escape($begin) + '[\s\S]*?' + [regex]::Escape($end))
        if ($re.IsMatch($Text)) { return $re.Replace($Text, { param($m) $block }, 1) }
        return $Text.TrimEnd() + "`n`n$block`n"
    }

    $text = [System.IO.File]::ReadAllText($File)
    $text = Set-Generated $text 'rust' ("## Crates de Rust (generado con cargo-about)`n`n" + $rust)
    $text = Set-Generated $text 'js' ("## Paquetes JavaScript de produccion (generado con pnpm licenses)`n`n" + $js)
    [System.IO.File]::WriteAllText($File, $text, (New-Object System.Text.UTF8Encoding($false)))
    Write-Host "Actualizado $File"
}
finally { Pop-Location }
