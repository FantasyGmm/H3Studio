$root = $PSScriptRoot
$env:TEMP = $env:TMP = $env:TMPDIR = "$root\work\tmp"
$env:CARGO_TARGET_DIR = "$root\build"
$env:TAURI_DIR = "$root\tools\tauri"
New-Item -ItemType Directory -Force -Path $env:TEMP, $env:CARGO_TARGET_DIR | Out-Null

# A normal checkout uses the Rust and MSVC tools already on PATH. The optional
# self-contained workspace also carries its own compiler, SDK and Cargo cache.
if (!(Test-Path -LiteralPath "$root\tools\local\bin\cargo.exe")) {
    return
}
$env:RUSTUP_HOME = "$root\tools\rustup"
$env:CARGO_HOME = "$root\tools\cargo"
$env:CARGO_NET_OFFLINE = 'true'
$env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
$env:PYTHONDONTWRITEBYTECODE = '1'
$env:PYTHONPYCACHEPREFIX = "$root\work\pycache"
$env:PIP_CACHE_DIR = "$root\work\pip"
$env:CARGO_HTTP_TIMEOUT = '90'
$env:PATH = "$root\tools\local\bin;$root\tools\resource;$env:PATH"
$env:LIB = "$root\tools\crt;$root\tools\kits\c\um\x64;$root\tools\kits\c\ucrt\x64"
$env:RC = "$root\tools\resource\rc.exe"
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = "$root\tools\local\lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe"
$env:CARGO_BUILD_JOBS = '3'
New-Item -ItemType Directory -Force -Path $env:RUSTUP_HOME,$env:CARGO_HOME | Out-Null
