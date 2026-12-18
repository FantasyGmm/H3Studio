param([switch]$Nvenc,[switch]$OpticalFlow,[switch]$Monitor)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\env.ps1"
$env:H3_TEST_HELPER = "$root\work\tmp\queue-helper.exe"
$compilerArgs = @()
if ($env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER) {
    $compilerArgs += @('-C', "linker=$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER")
}
rustc --edition=2021 "$root\tests\helper.rs" @compilerArgs -o "$env:H3_TEST_HELPER"
if ($LASTEXITCODE) { throw 'Fixture build failed' }
$testArgs = @('--include-ignored')
if (!$Nvenc) { $testArgs += @('--skip','hardware_nvenc') }
if (!$OpticalFlow) { $testArgs += @('--skip','hardware_optical_flow') }
if (!$Monitor) { $testArgs += @('--skip','hardware_monitor_live') }
if (!(Test-Path -LiteralPath "$root\tools\media\ffmpeg.exe")) {
    if ($Nvenc -or $OpticalFlow) { throw 'GPU tests require tools\media\ffmpeg.exe' }
    Write-Host 'FFmpeg is not installed in tools\media. Skipping media integration tests.'
    $testArgs += @('--skip','real_encoders','--skip','export_queue_and_reuse')
}
cargo test --release --locked --manifest-path "$root\studio\Cargo.toml" -- @testArgs
if ($LASTEXITCODE) { throw 'Tests failed' }
