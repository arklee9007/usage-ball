$UsageBallRoot = Split-Path -Parent $PSScriptRoot
$UsageBallWork = Join-Path $UsageBallRoot '.work'
$UsageBallLlvm = Get-ChildItem -LiteralPath $UsageBallWork -Directory -Filter 'llvm-mingw-*' | Select-Object -First 1
$UsageBallRc = Get-ChildItem -LiteralPath (Join-Path $UsageBallWork 'sdk-tools\bin') -Recurse -Filter rc.exe | Where-Object { $_.Directory.Name -eq 'x64' } | Select-Object -First 1
$env:CARGO_HOME = Join-Path $UsageBallWork 'cargo'
$env:RUSTUP_HOME = Join-Path $UsageBallWork 'rustup'
$env:TMP = Join-Path $UsageBallWork 'temp'
$env:TEMP = $env:TMP
New-Item -ItemType Directory -Force $env:TEMP | Out-Null
$env:npm_config_cache = Join-Path $UsageBallWork 'npm'
$env:PATH = "$env:CARGO_HOME\bin;$($UsageBallLlvm.FullName)\bin;$($UsageBallRc.DirectoryName);$env:PATH"
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = Join-Path $UsageBallLlvm.FullName 'bin\lld-link.exe'
$env:CC_x86_64_pc_windows_msvc = Join-Path $UsageBallLlvm.FullName 'bin\clang-cl.exe'
$env:CXX_x86_64_pc_windows_msvc = $env:CC_x86_64_pc_windows_msvc
$env:CFLAGS_x86_64_pc_windows_msvc = '--no-default-config --target=x86_64-pc-windows-msvc'
$env:CXXFLAGS_x86_64_pc_windows_msvc = $env:CFLAGS_x86_64_pc_windows_msvc
$env:AR_x86_64_pc_windows_msvc = Join-Path $UsageBallLlvm.FullName 'bin\llvm-lib.exe'
$UsageBallSdk = Join-Path $UsageBallWork 'msvc\sdk'
$UsageBallCrt = Join-Path $UsageBallWork 'msvc\crt'
$UsageBallUcrtInclude = Get-ChildItem -LiteralPath "$UsageBallSdk\include" -Directory -Recurse -Filter ucrt | Select-Object -First 1
$UsageBallUcrtLib = Get-ChildItem -LiteralPath "$UsageBallSdk\lib" -Recurse -Filter ucrt.lib | Where-Object {$_.Directory.Name -in 'x64','x86_64'} | Select-Object -First 1
$env:INCLUDE = "$UsageBallCrt\include;$UsageBallSdk\include\um;$UsageBallSdk\include\shared;$($UsageBallUcrtInclude.FullName)"
$env:LIB = "$UsageBallCrt\lib\x86_64;$UsageBallSdk\lib\um\x86_64;$($UsageBallUcrtLib.DirectoryName)"
