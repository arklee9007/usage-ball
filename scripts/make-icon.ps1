$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$python = 'D:\Anaconda3\python.exe'
if (-not (Test-Path $python)) {
    $python = 'python'
}
& $python (Join-Path $PSScriptRoot 'build-brand-icons.py')
if ($LASTEXITCODE) { throw 'Icon generation failed' }
