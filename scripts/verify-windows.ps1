#requires -Version 5.1
# Read-only. No UI, controller reads, settings, elevation or background jobs.
# Exit 0 = completed, 1 = invalid
# package or platform, 2 = flight-app exclusion or an inconclusive safety check.
[CmdletBinding()]
param([switch]$GuardOnly)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') {
    Write-Warning 'Se necesita Windows.'
    exit 1
}

# Process names cover other sessions. Local\ is scoped to the current session,
# so an SSH check cannot rule out a mutex in the interactive desktop session.
# This snapshot cannot prevent a concurrent launch.
function Test-FlightMutexAbsent {
    [System.Threading.Mutex]$gate = $null
    try {
        return -not [System.Threading.Mutex]::TryOpenExisting('Local\cometa-rs', [ref]$gate)
    } finally {
        if ($null -ne $gate) { $gate.Dispose() }
    }
}

try {
    if (-not (Test-FlightMutexAbsent)) { throw 'flight mutex' }
    $excluded = @('cometa', 'ally-neo', 'Cometa-Setup-x64')
    foreach ($process in (Get-Process -ErrorAction Stop)) {
        if ($excluded -contains $process.ProcessName) { throw 'flight process' }
    }
    if (-not (Test-FlightMutexAbsent)) { throw 'flight mutex' }
} catch {
    Write-Warning 'Cometa o su instalador pueden estar activos. Se cancela la comprobacion.'
    exit 2
}
if ($GuardOnly) { exit 0 }

$architecture = $env:PROCESSOR_ARCHITEW6432
if (-not $architecture) { $architecture = $env:PROCESSOR_ARCHITECTURE }
if ($architecture -ne 'AMD64') {
    Write-Warning 'El paquete necesita Windows x64.'
    exit 1
}

if ($env:SSH_CONNECTION -or $env:SSH_CLIENT -or $env:SSH_TTY) {
    $mode = 'SSH'
} elseif (-not [Environment]::UserInteractive -or [Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0) {
    $mode = 'sin escritorio interactivo'
} elseif ($env:SESSIONNAME -like 'RDP-*') {
    $mode = 'escritorio remoto'
} else {
    $mode = 'escritorio interactivo probable'
}
Write-Output "Sesion: $mode. Arquitectura: x64. Sin indicios de Cometa en esta comprobacion."

# CIM reports the driver mode, not the physical panel orientation, Windows DPI,
# lock state, or whether the detached controllers are powered and paired.
try {
    $os = Get-CimInstance Win32_OperatingSystem -Property Version,BuildNumber
    Write-Output "Windows: $($os.Version), compilacion $($os.BuildNumber)."
} catch { Write-Warning 'Version de Windows no disponible.' }
try {
    $model = (Get-CimInstance Win32_ComputerSystem -Property Model).Model
    $version = (Get-CimInstance Win32_ComputerSystemProduct -Property Version).Version
    Write-Output "Modelo: $model, $version."
} catch { Write-Warning 'Modelo no disponible.' }
try {
    $modes = @(Get-CimInstance Win32_VideoController -Property CurrentHorizontalResolution,CurrentVerticalResolution,CurrentRefreshRate |
        Where-Object { $_.CurrentHorizontalResolution -and $_.CurrentVerticalResolution })
    if (-not $modes.Count) { throw 'no mode' }
    foreach ($video in $modes) {
        $rate = if ($video.CurrentRefreshRate -gt 1) { "$($video.CurrentRefreshRate) Hz" } else { 'Hz desconocidos' }
        Write-Output "Resolucion del controlador: $($video.CurrentHorizontalResolution) x $($video.CurrentVerticalResolution), $rate."
    }
} catch { Write-Warning 'Resolucion no disponible.' }
try {
    $batteries = @(Get-CimInstance Win32_Battery -Property EstimatedChargeRemaining,BatteryStatus)
    if (-not $batteries.Count) { throw 'no battery' }
    foreach ($battery in $batteries) {
        $charge = $battery.EstimatedChargeRemaining
        $level = if ($null -ne $charge -and $charge -le 100) { "$charge %" } else { 'nivel desconocido' }
        Write-Output "Bateria: $level, codigo de estado CIM $($battery.BatteryStatus)."
    }
} catch { Write-Warning 'Bateria no disponible.' }

# Check integrity, not authorship. Never follow absolute paths, traversal,
# alternate data streams, links, or junctions listed in a checksum file.
$root = Split-Path -Parent $PSScriptRoot
function Get-PackageFile([string]$relative) {
    $path = $root
    foreach ($part in $relative.Split('\')) {
        if (-not $part -or $part -match '[<>:"|?*\x00-\x1f]|[ .]$|^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(\.|$)') {
            throw 'invalid package path'
        }
        $path = Join-Path $path $part
        $item = Get-Item -LiteralPath $path -Force
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'link in package' }
    }
    if ($item.PSIsContainer) { throw 'directory in package' }
    return $path
}

try {
    $required = @(
        'legion-panel.exe', 'Practicar.exe', 'Escritorio.exe', 'Laboratorio.exe', 'LABORATORIO.md', 'LEEME.txt', 'licenses\dependencies.txt',
        'licenses\rust-library.html', 'licenses\llvm-mingw.txt',
        'scripts\verify-windows.ps1', 'scripts\create-shortcut.ps1'
    )
    $manifest = Get-PackageFile 'SHA256SUMS.txt'
    $seen = @{}
    foreach ($line in (Get-Content -LiteralPath $manifest -Encoding UTF8)) {
        if ([string]::IsNullOrWhiteSpace($line)) { continue }
        if ($line -notmatch '^([a-f0-9]{64}) [ *](.+)$') { throw 'bad checksum line' }
        $expected = $Matches[1]
        $relative = $Matches[2].Replace('/', '\')
        if ($relative.StartsWith('.\')) { $relative = $relative.Substring(2) }
        if ($relative -notin $required -or $seen.ContainsKey($relative)) { throw 'unexpected entry' }
        $file = Get-PackageFile $relative
        if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) { throw 'hash mismatch' }
        $seen[$relative] = $true
    }
    if ($seen.Count -ne $required.Count) { throw 'incomplete manifest' }
    Write-Output "SHA-256 correcto en $($seen.Count) archivos del manifiesto, incluidos los cuatro ejecutables."
} catch {
    Write-Warning 'Paquete incompleto, manifiesto invalido o SHA-256 incorrecto. No abras el ejecutable.'
    exit 1
}
exit 0
