# Seraphin PDF: convierte un documento con Microsoft Office (COM, sin interfaz).
#
#   office-convert.ps1 -Input <ruta> -Output <ruta> -App Word|Excel|PowerPoint [-To pdf|docx]
#
# Codigos de salida: 0 = correcto, 2 = requiere contrasena, 3 = archivo danado, 1 = otro error.
# Imprime `SPPID:<pid>` cuando ha lanzado una instancia propia de la aplicacion, para que quien
# lo invoca pueda matar SOLO ese proceso si cancela o vence el tiempo (nunca uno del usuario).
# Solo ASCII: Windows PowerShell 5.1 lee los scripts sin BOM con la pagina de codigos del sistema.
# Limitacion conocida: Office puede descargar contenido remoto (plantillas adjuntas, imagenes
# vinculadas, INCLUDEPICTURE) cuando es el motor activo. Mitigaciones: el motor entrega una copia
# con las relaciones OOXML externas (TargetMode="External") eliminadas, no se le da HTML,
# UpdateLinks=0, AutomationSecurity=3 (sin macros), contrasena de apertura ficticia (un archivo
# cifrado falla al instante) y sin contrasenas de escritura. Ver README, seccion Motores.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][Alias('Input')][string]$InputPath,
    [Parameter(Mandatory = $true)][Alias('Output')][string]$OutputPath,
    [Parameter(Mandatory = $true)][ValidateSet('Word', 'Excel', 'PowerPoint')][string]$App,
    [ValidateSet('pdf', 'docx')][string]$To = 'pdf'
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$procName = @{ Word = 'WINWORD'; Excel = 'EXCEL'; PowerPoint = 'POWERPNT' }[$App]
$progId = "$App.Application"

function Get-ProcIds([string]$name) {
    @(Get-Process -Name $name -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
}

function Exit-WithError([System.Exception]$e) {
    $m = "$($e.Message)"
    [Console]::Error.WriteLine($m)
    if ($m -match 'password|contrase') { exit 2 }
    if ($m -match 'corrupt|damaged|dana|unreadable|illegible|not a valid|no es v') { exit 3 }
    exit 1
}

$before = Get-ProcIds $procName
$t0 = (Get-Date).AddSeconds(-1)

function Get-NewProcIds {
    # Nuevos respecto a antes Y creados despues de que empezo el script.
    @(Get-Process -Name $procName -ErrorAction SilentlyContinue | Where-Object {
        $before -notcontains $_.Id -and $(try { $_.StartTime -ge $t0 } catch { $false })
    } | ForEach-Object { $_.Id })
}
# Contrasena ficticia: si el archivo esta cifrado, Open falla al momento con "contrasena
# incorrecta" (codigo 2) en vez de quedarse esperando en un dialogo invisible. Un archivo sin
# cifrar la ignora.
$noPassword = 'sp-sin-contrasena'
$missing = [System.Reflection.Missing]::Value
$office = $null
$doc = $null
$owned = $false
$code = 0
try {
    $office = New-Object -ComObject $progId
    # La instancia propia es el proceso nuevo que no existia antes. Si Office reutilizo una
    # instancia del usuario no aparece ninguno y NO se cierra al terminar.
    for ($i = 0; $i -lt 20 -and -not $owned; $i++) {
        $new = Get-NewProcIds
        if ($new.Count -ge 1) {
            $owned = $true
            [Console]::Out.WriteLine("SPPID:$($new[0])")
            [Console]::Out.Flush()
        } else {
            Start-Sleep -Milliseconds 100
        }
    }

    switch ($App) {
        'Word' {
            $office.Visible = $false
            $office.DisplayAlerts = 0
            # msoAutomationSecurityForceDisable: sin macros.
            $office.AutomationSecurity = 3
            # Documents.Open(FileName, ConfirmConversions, ReadOnly, AddToRecentFiles,
            #   PasswordDocument, PasswordTemplate, Revert, WritePasswordDocument)
            $doc = $office.Documents.Open($InputPath, $false, $true, $false,
                $noPassword, $missing, $false, $missing)
            if ($To -eq 'docx') {
                # wdFormatXMLDocument = 12
                $doc.SaveAs2($OutputPath, 12)
            } else {
                # wdExportFormatPDF = 17
                $doc.ExportAsFixedFormat($OutputPath, 17)
            }
            $doc.Close(0)
        }
        'Excel' {
            $office.Visible = $false
            $office.DisplayAlerts = $false
            $office.AutomationSecurity = 3
            # Workbooks.Open(FileName, UpdateLinks = nunca, ReadOnly, Format, Password,
            #   WriteResPassword, IgnoreReadOnlyRecommended)
            $doc = $office.Workbooks.Open($InputPath, 0, $true, $missing,
                $noPassword, $missing, $true)
            # xlTypePDF = 0
            $doc.ExportAsFixedFormat(0, $OutputPath)
            $doc.Close($false)
        }
        'PowerPoint' {
            $office.DisplayAlerts = 1
            $office.AutomationSecurity = 3
            # Presentations.Open(FileName, ReadOnly, Untitled, WithWindow). No admite contrasena:
            # los .ppt/.pptx cifrados los detecta antes el motor (sniff) y nunca llegan aqui.
            $doc = $office.Presentations.Open($InputPath, -1, 0, 0)
            # ppSaveAsPDF = 32
            $doc.SaveAs($OutputPath, 32)
            $doc.Close()
        }
    }
    if ($null -ne $doc) { try { [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($doc) } catch { } }
    $doc = $null
} catch {
    $err = $_.Exception
    try {
        if ($null -ne $doc) {
            switch ($App) {
                'Word' { $doc.Close(0) }
                'Excel' { $doc.Close($false) }
                'PowerPoint' { $doc.Close() }
            }
        }
    } catch { }
    $code = -1
    $script:lastError = $err
} finally {
    if ($null -ne $doc) {
        try { [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($doc) } catch { }
        $doc = $null
    }
    try {
        if ($owned -and $null -ne $office) {
            if ($App -eq 'Word') { $office.Quit(0) } else { $office.Quit() }
        }
    } catch { }
    if ($null -ne $office) {
        try { [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($office) } catch { }
    }
}

if ($code -eq -1) { Exit-WithError $script:lastError }
exit 0
