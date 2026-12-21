# SPDX-License-Identifier: MIT OR Apache-2.0
# Removes what install.ps1 put on this machine. Your comps, the layout and the
# comps you never saved (%APPDATA%\ProtoStar) stay.
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot

$open = Get-Process -Name 'protostar-app', 'protostar' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($here + '\', [StringComparison]::OrdinalIgnoreCase) }
if ($open) { throw 'ProtoStar is open. Save your work, close it, and run this again.' }

# Only what points at this copy.
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\ProtoStar'
if ((Get-ItemProperty $entry -ErrorAction SilentlyContinue).InstallLocation -eq $here) {
    Remove-Item $entry -Recurse
    $link = Join-Path ([Environment]::GetFolderPath('Programs')) 'ProtoStar.lnk'
    if (Test-Path $link) { Remove-Item $link }
    $classes = 'HKCU:\Software\Classes'
    if (Test-Path "$classes\ProtoStar.comp") { Remove-Item "$classes\ProtoStar.comp" -Recurse }
    Remove-ItemProperty "$classes\.comp\OpenWithProgids" -Name 'ProtoStar.comp' -ErrorAction SilentlyContinue
}

# The files it installed, by name, and the folder only if that leaves it empty.
foreach ($f in Get-Content (Join-Path $here 'files.txt')) {
    $p = Join-Path $here $f
    if (Test-Path $p) { Remove-Item $p }
}
if (-not (Get-ChildItem $here -Force | Select-Object -First 1)) {
    Set-Location $env:TEMP
    Remove-Item $here
}
Write-Host 'ProtoStar is removed. Your comps and settings are where they were.'
