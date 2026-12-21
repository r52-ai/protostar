# SPDX-License-Identifier: MIT OR Apache-2.0
# Builds ProtoStar for Windows and packs it: dist\ProtoStar-<version>-windows.zip.
# Run from anywhere; needs only Rust. The C runtime is linked in, so the machine
# it goes to needs nothing installed.
$ErrorActionPreference = 'Stop'
$root = Split-Path (Split-Path $PSScriptRoot)
Push-Location $root
try {
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    cargo build --release --locked -p protostar-app -p protostar-cli --target-dir target\package
    if ($LASTEXITCODE) { throw 'The build failed.' }
    $meta = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
    if ($LASTEXITCODE) { throw "Can't read the crates." }
    $version = ($meta.packages | Where-Object name -eq 'protostar-app').version

    $name = "ProtoStar-$version-windows"
    $out = Join-Path $root "dist\$name"
    if (Test-Path $out) { Remove-Item $out -Recurse -Force }
    New-Item -ItemType Directory $out | Out-Null

    $bin = 'target\package\release'
    Copy-Item "$bin\protostar-app.exe", "$bin\protostar.exe", 'LICENSE-MIT', 'LICENSE-APACHE' $out
    foreach ($f in 'protostar.ico', 'install.ps1', 'uninstall.ps1', 'README.txt', 'Install ProtoStar.cmd') {
        Copy-Item (Join-Path $PSScriptRoot $f) $out
    }
    Copy-Item 'lessons\book.html' "$out\lessons.html"
    Set-Content "$out\version.txt" $version -Encoding ascii

    # The licences of everything built in: each crate's own files, and the fonts'.
    $text = New-Object System.Text.StringBuilder
    foreach ($p in $meta.packages | Where-Object { $_.name -notlike 'protostar-*' } | Sort-Object name, version) {
        [void]$text.AppendLine(('=' * 78)).AppendLine("$($p.name) $($p.version)  ($($p.license))").AppendLine($p.repository)
        Get-ChildItem (Split-Path $p.manifest_path) -File | Where-Object Name -match '^(LICEN[CS]E|COPYING|NOTICE)' |
            ForEach-Object { [void]$text.AppendLine().AppendLine([IO.File]::ReadAllText($_.FullName)) }
    }
    foreach ($f in Get-ChildItem 'crates\protostar-app\assets\fonts\*-OFL.txt') {
        [void]$text.AppendLine(('=' * 78)).AppendLine($f.BaseName).AppendLine([IO.File]::ReadAllText($f.FullName))
    }
    [IO.File]::WriteAllText("$out\THIRD-PARTY-LICENCES.txt", $text.ToString())

    # What install.ps1 copies and uninstall.ps1 removes.
    @('protostar-app.exe', 'protostar.exe', 'protostar.ico', 'LICENSE-MIT', 'LICENSE-APACHE',
        'THIRD-PARTY-LICENCES.txt', 'README.txt', 'lessons.html', 'version.txt', 'uninstall.ps1', 'files.txt') |
        Set-Content "$out\files.txt" -Encoding ascii
    Compress-Archive $out "$out.zip" -Force
    Get-Item "$out.zip"
} finally {
    Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
    Pop-Location
}
