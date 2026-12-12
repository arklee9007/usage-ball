param([Parameter(Mandatory=$true)][string]$SevenZip)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$release = Join-Path $root 'src-tauri\target\release'
$installer = Join-Path $release 'bundle\nsis\Usage-Ball-1.1.1-x64-setup.exe'
$built = Join-Path $release 'usage-ball.exe'
$stage = Join-Path $release 'nsis-payload-verified'
New-Item -ItemType Directory -Force $stage | Out-Null
& $SevenZip e $installer usage-ball.exe "-o$stage" -y | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Could not extract NSIS payload' }
$payload = Join-Path $stage 'usage-ball.exe'
$raw = [IO.File]::ReadAllBytes($built)
$packed = [IO.File]::ReadAllBytes($payload)
if ($raw.Length -ne $packed.Length) { throw 'Payload length differs from build output' }
$diff = [Collections.Generic.List[int]]::new()
for ($i = 0; $i -lt $raw.Length; $i++) { if ($raw[$i] -ne $packed[$i]) { $diff.Add($i) } }
if ($diff.Count -ne 3 -or $diff[1] -ne $diff[0]+1 -or $diff[2] -ne $diff[0]+2 -or [Text.Encoding]::ASCII.GetString($raw,$diff[0],3) -ne 'UNK' -or [Text.Encoding]::ASCII.GetString($packed,$diff[0],3) -ne 'NSS') { throw 'Unexpected payload differences; refusing to normalize' }
Copy-Item $built (Join-Path $stage 'usage-ball-unpatched.exe') -Force
Copy-Item $payload $built -Force
if ((Get-FileHash $built).Hash -ne (Get-FileHash $payload).Hash) { throw 'Release output hash mismatch' }
Write-Output "NSIS payload verified; 3 bundle marker bytes at offset $($diff[0]); release SHA256 $((Get-FileHash $built).Hash)"
