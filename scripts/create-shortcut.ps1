#requires -Version 5.1
# Run from an extracted package. No automatic startup, elevation, execution
# policy changes or app launches. Only the current user's desktop is targeted.
[CmdletBinding()]
param([switch]$Add, [switch]$Remove)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($Add.IsPresent -eq $Remove.IsPresent) {
    Write-Warning 'Usa exactamente una opcion: -Add para crear o -Remove para quitar el acceso.'
    exit 1
}

# Keep removal possible after deleting the executable. Creation also checks
# all required package checksums. Both paths use the same flight guard.
if ($Add) {
    & (Join-Path $PSScriptRoot 'verify-windows.ps1')
} else {
    & (Join-Path $PSScriptRoot 'verify-windows.ps1') -GuardOnly
}
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root 'legion-panel.exe'
$desktop = [Environment]::GetFolderPath([Environment+SpecialFolder]::DesktopDirectory)
if (-not $desktop -or -not (Test-Path -LiteralPath $desktop -PathType Container)) {
    Write-Warning 'No se ha encontrado el escritorio de este usuario.'
    exit 1
}
$path = Join-Path $desktop 'Legion Panel.lnk'
$marker = 'Legion Panel (portable) - legion-panel:desktop:v1'
$exists = Test-Path -LiteralPath $path
if ($Add -and $exists) {
    Write-Warning 'Ya existe Legion Panel.lnk. No se ha reemplazado.'
    exit 1
}
if ($Remove -and -not $exists) {
    Write-Output 'No hay acceso que quitar.'
    exit 0
}

try {
    $shell = New-Object -ComObject WScript.Shell
    if ($Add) {
        # Save under a unique temporary name on the same volume. File.Move
        # refuses to overwrite a shortcut that appeared since the check.
        $temp = Join-Path $desktop ("LegionPanel-{0}.lnk" -f [Guid]::NewGuid().ToString('N'))
        if (Test-Path -LiteralPath $temp) { throw 'temporary name collision' }
        try {
            $shortcut = $shell.CreateShortcut($temp)
            $shortcut.TargetPath = $target
            $shortcut.WorkingDirectory = $root
            $shortcut.Description = $marker
            $shortcut.IconLocation = "$target,0"
            $shortcut.Save()
            [IO.File]::Move($temp, $path)
        } finally {
            if ([IO.File]::Exists($temp)) { [IO.File]::Delete($temp) }
        }
        Write-Output 'Acceso de escritorio creado. El panel no se ha iniciado.'
    } else {
        # Never delete a link to another copy, an edited command, or a link
        # not marked as ours. This ownership check is not a digital signature.
        $item = Get-Item -LiteralPath $path -Force
        if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'unexpected item type'
        }
        $shortcut = $shell.CreateShortcut($path)
        if ($shortcut.Description -cne $marker -or $shortcut.TargetPath -ne $target -or
            $shortcut.WorkingDirectory -ne $root -or $shortcut.Arguments) {
            throw 'not our link'
        }
        [IO.File]::Delete($path)
        Write-Output 'Acceso de escritorio retirado. El paquete se conserva.'
    }
} catch {
    Write-Warning 'Acceso no reconocido, modificado o no disponible. Operacion cancelada.'
    exit 1
}
exit 0
