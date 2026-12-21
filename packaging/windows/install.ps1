# SPDX-License-Identifier: MIT OR Apache-2.0
# Installs ProtoStar for the person running it. Needs no administrator.
#   -To FOLDER     where to put it (default: %LOCALAPPDATA%\Programs\ProtoStar)
#   -NoShortcuts   leave the Start menu and the registry alone
param([string]$To = (Join-Path $env:LOCALAPPDATA 'Programs\ProtoStar'), [switch]$NoShortcuts)
$ErrorActionPreference = 'Stop'

$app = Join-Path $To 'protostar-app.exe'
$open = Get-Process -Name 'protostar-app', 'protostar' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($To + '\', [StringComparison]::OrdinalIgnoreCase) }
if ($open) { throw 'ProtoStar is open. Save your work, close it, and run this again.' }
if ((Test-Path $To) -and (Get-ChildItem $To -Force | Select-Object -First 1) -and -not (Test-Path $app)) {
    throw "$To has other files in it. Give an empty folder with -To."
}

New-Item -ItemType Directory -Force $To | Out-Null
$files = Get-Content (Join-Path $PSScriptRoot 'files.txt')
foreach ($f in $files) { Copy-Item (Join-Path $PSScriptRoot $f) (Join-Path $To $f) -Force }

if (-not $NoShortcuts) {
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut(
        (Join-Path ([Environment]::GetFolderPath('Programs')) 'ProtoStar.lnk'))
    $link.TargetPath = $app
    $link.WorkingDirectory = [Environment]::GetFolderPath('MyDocuments')
    $link.IconLocation = Join-Path $To 'protostar.ico'
    $link.Description = 'Node compositor'
    $link.Save()

    # Offered under Open with for .comp. Fusion uses .comp as well, so whatever
    # opens it now still does.
    $classes = 'HKCU:\Software\Classes'
    New-Item "$classes\ProtoStar.comp\shell\open\command" -Force | Out-Null
    Set-Item "$classes\ProtoStar.comp" 'ProtoStar comp'
    Set-Item "$classes\ProtoStar.comp\shell\open\command" "`"$app`" `"%1`""
    if (-not (Test-Path "$classes\.comp\OpenWithProgids")) {
        New-Item "$classes\.comp\OpenWithProgids" -Force | Out-Null
    }
    New-ItemProperty "$classes\.comp\OpenWithProgids" -Name 'ProtoStar.comp' -Value '' -Force | Out-Null

    $entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\ProtoStar'
    New-Item $entry -Force | Out-Null
    $remove = Join-Path $To 'uninstall.ps1'
    $values = @{
        DisplayName     = 'ProtoStar'
        DisplayVersion  = (Get-Content (Join-Path $PSScriptRoot 'version.txt')).Trim()
        Publisher       = 'r52.ai'
        InstallLocation = $To
        DisplayIcon     = Join-Path $To 'protostar.ico'
        UninstallString = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$remove`""
    }
    foreach ($v in $values.GetEnumerator()) { Set-ItemProperty $entry $v.Key $v.Value }
    Set-ItemProperty $entry NoModify 1 -Type DWord
    Set-ItemProperty $entry NoRepair 1 -Type DWord
}

Write-Host "ProtoStar is in $To."
if (-not $NoShortcuts) { Write-Host 'Open it from the Start menu.' }
Write-Host ''
Write-Host 'To let Claude Code drive it:'
Write-Host "  claude mcp add protostar -- `"$(Join-Path $To 'protostar.exe')`" mcp"
