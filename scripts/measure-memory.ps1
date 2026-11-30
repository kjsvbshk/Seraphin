# Mide el pico de memoria de la prueba `redact_a_long_scanned_form` (crates/sp-docops/tests/memory.rs)
# dentro de un Job Object con tope: cuenta todo el árbol (qpdf incluido). Si se pasa del tope,
# Windows le niega la memoria y la prueba falla.
#
#   scripts/measure-memory.ps1 -Dir C:\ruta\temporal [-Pages 100] [-Fields primera|todas] [-KeepText] [-CapMB 1536] [-Profile release|debug]
#
# Compila antes con `cargo test --release -j 1 -p sp-docops --test memory --no-run` (o sin
# `--release` y `-Profile debug`).
param(
    [Parameter(Mandatory = $true)][string]$Dir,
    [int]$Pages = 100,
    [ValidateSet('primera', 'todas')][string]$Fields = 'primera',
    [switch]$KeepText,
    [int]$CapMB = 1536,
    [ValidateSet('release', 'debug')][string]$Profile = 'release',
    # `redibujar`: solo `redraw_form_fields`.
    [string]$Step = ''
)
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class SpJob {
    [StructLayout(LayoutKind.Sequential)]
    struct Basic {
        public long PerProcessUserTimeLimit, PerJobUserTimeLimit;
        public uint LimitFlags;
        public UIntPtr MinimumWorkingSetSize, MaximumWorkingSetSize;
        public uint ActiveProcessLimit;
        public UIntPtr Affinity;
        public uint PriorityClass, SchedulingClass;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Io { public ulong a, b, c, d, e, f; }
    [StructLayout(LayoutKind.Sequential)]
    struct Extended {
        public Basic BasicLimitInformation;
        public Io IoInfo;
        public UIntPtr ProcessMemoryLimit, JobMemoryLimit, PeakProcessMemoryUsed, PeakJobMemoryUsed;
    }
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr CreateJobObject(IntPtr attributes, string name);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetInformationJobObject(IntPtr job, int kind, ref Extended info, int size);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool QueryInformationJobObject(IntPtr job, int kind, out Extended info, int size, IntPtr ret);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);

    public static IntPtr Create(ulong capBytes) {
        IntPtr job = CreateJobObject(IntPtr.Zero, null);
        var info = new Extended();
        // JOB_OBJECT_LIMIT_JOB_MEMORY | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        info.BasicLimitInformation.LimitFlags = 0x200 | 0x2000;
        info.JobMemoryLimit = new UIntPtr(capBytes);
        if (!SetInformationJobObject(job, 9, ref info, Marshal.SizeOf(info)))
            throw new Exception("SetInformationJobObject " + Marshal.GetLastWin32Error());
        return job;
    }
    public static void Assign(IntPtr job, IntPtr process) {
        if (!AssignProcessToJobObject(job, process))
            throw new Exception("AssignProcessToJobObject " + Marshal.GetLastWin32Error());
    }
    public static ulong Peak(IntPtr job) {
        Extended info;
        if (!QueryInformationJobObject(job, 9, out info, Marshal.SizeOf(typeof(Extended)), IntPtr.Zero))
            throw new Exception("QueryInformationJobObject " + Marshal.GetLastWin32Error());
        return info.PeakJobMemoryUsed.ToUInt64();
    }
}
'@

$root = Split-Path -Parent $PSScriptRoot
$exe = Get-ChildItem (Join-Path $root "target\$Profile\build") -Recurse -Filter 'memory-*.exe' |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $exe) { throw "Compila antes: cargo test -j 1 -p sp-docops --test memory --no-run (perfil $Profile)" }

$env:SP_MEMORY_DIR = $Dir
$env:SP_MEMORY_PAGES = "$Pages"
$env:SP_MEMORY_FIELDS = $Fields
$env:SP_MEMORY_KEEP_TEXT = if ($KeepText) { '1' } else { '0' }
$env:SP_REQUIRE_QPDF = '1'
$env:SP_MEMORY_STEP = $Step

$job = [SpJob]::Create([uint64]$CapMB * 1MB)
$start = New-Object System.Diagnostics.ProcessStartInfo
$start.FileName = $exe.FullName
$start.Arguments = '--ignored --exact redact_a_long_scanned_form --nocapture --test-threads=1'
$start.WorkingDirectory = Join-Path $root 'crates\sp-docops'
$start.UseShellExecute = $false
$process = [System.Diagnostics.Process]::Start($start)
[SpJob]::Assign($job, $process.Handle)
$process.WaitForExit()
$peak = [SpJob]::Peak($job) / 1MB
'{0} | tope {1} MB | pico {2:N0} MB | salida {3}' -f $exe.Name, $CapMB, $peak, $process.ExitCode
exit $process.ExitCode
