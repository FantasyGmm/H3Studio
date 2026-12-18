$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1"
cargo build --release --locked --manifest-path "$root\studio\Cargo.toml"
if ($LASTEXITCODE) { throw 'H3 Studio build failed' }
$dest = "$root\H3 Studio.exe"
Copy-Item -LiteralPath "$env:CARGO_TARGET_DIR\release\h3-studio.exe" -Destination $dest -Force
Get-Item -LiteralPath $dest | Select-Object FullName,Length,LastWriteTime
