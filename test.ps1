param([switch]$Nvenc,[switch]$OpticalFlow,[switch]$Monitor,[string]$EngineModel)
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
if ($EngineModel) {
    $env:H3_STUDIO_REAL_MODEL = (Resolve-Path -LiteralPath $EngineModel).Path
    $testArgs += @('--test-threads=1')
} else { $testArgs += @('--skip','local_engine_smoke') }
if (!$env:H3_MEDIA_VERIFY) { $testArgs += @('--skip','real_enhancement') }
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
