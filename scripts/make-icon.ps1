$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$icons = Join-Path $root 'src-tauri\icons'
$output = Join-Path $root '.work\icons'
& (Join-Path $root 'node_modules\.bin\tauri.cmd') icon (Join-Path $icons 'icon.svg') --output $output
if ($LASTEXITCODE) { throw 'Icon generation failed' }
foreach ($name in 'icon.ico','icon.png') {
    Copy-Item -LiteralPath (Join-Path $output $name) -Destination $icons -Force
}
