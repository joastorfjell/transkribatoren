# Byggemiljø for Windows. Kjør «. .\skript\miljo.ps1» før cargo-kommandoer.
# Henter cmake, libclang, Vulkan SDK og sherpa-onnx til .tools\ første gang. Installerer ingenting i systemet.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$rot = Split-Path $PSScriptRoot
$verktoy = Join-Path $rot '.tools'
New-Item -ItemType Directory -Force "$verktoy\sherpa" | Out-Null

function Get-Verifisert($Url, $Sti, $Sha) {
    if (Test-Path $Sti) { return }
    Write-Host "Henter $(Split-Path $Sti -Leaf)"
    # -C - gjenopptar hvis nettet faller ut.
    foreach ($i in 1..20) {
        & curl.exe -sSfL -C - -o "$Sti.part" $Url
        if ($LASTEXITCODE -eq 0) { break }
        Start-Sleep 3
    }
    $faktisk = (Get-FileHash "$Sti.part" -Algorithm SHA256).Hash
    if ($faktisk -ne $Sha) { throw "Kontrollsummen for $Sti stemmer ikke: $faktisk" }
    Move-Item "$Sti.part" $Sti
}

if (-not (Test-Path "$verktoy\venv\Lib\site-packages\clang\native\libclang.dll")) {
    python -m venv "$verktoy\venv"
    & "$verktoy\venv\Scripts\python.exe" -m pip install -q cmake libclang
    if ($LASTEXITCODE -ne 0) { throw 'pip feilet' }
}
Get-Verifisert 'https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.4/sherpa-onnx-v2.0.4-win-x64-static-MT-Release-lib.tar.bz2' `
    "$verktoy\sherpa\sherpa-onnx-v2.0.4-win-x64-static-MT-Release-lib.tar.bz2" 'e20324f24f74efd6977b7b17bd21f0304e019c49f57f03fc81b40302c29a2be3'
# Nyere SDK-er avviser shaderne i whisper.cpp 1.8.3 (RoundingModeRTE oppgitt to ganger).
if (-not (Test-Path "$verktoy\vulkan\Bin\glslc.exe")) {
    Get-Verifisert 'https://sdk.lunarg.com/sdk/download/1.4.335.0/windows/vulkansdk-windows-X64-1.4.335.0.exe' "$verktoy\vulkansdk.exe" '15096bafc1488177b094fe5f5c8070e8cb5331d665f6905ebbaa44a75cfa316c'
    $p = Start-Process "$verktoy\vulkansdk.exe" -Wait -PassThru -ArgumentList '--root', "`"$verktoy\vulkan`"", '--accept-licenses', '--default-answer', '--confirm-command', 'install', 'copy_only=1'
    if ($p.ExitCode -ne 0) { throw 'Kunne ikke pakke ut Vulkan SDK' }
}

$env:CMAKE = "$verktoy\venv\Lib\site-packages\cmake\data\bin\cmake.exe"
$env:LIBCLANG_PATH = "$verktoy\venv\Lib\site-packages\clang\native"
$env:SHERPA_ONNX_ARCHIVE_DIR = "$verktoy\sherpa"
$env:VULKAN_SDK = "$verktoy\vulkan"
# Uten disse bygges whisper.cpp uten optimalisering: cmake-pakken fjerner /O2 for Visual Studio.
$env:CMAKE_C_FLAGS_RELEASE = '-O2 -Ob2 -DNDEBUG -MT'
$env:CMAKE_CXX_FLAGS_RELEASE = '-O2 -Ob2 -DNDEBUG -MT -utf-8'
# Vulkan-byggingen overskrider Windows' grense på 260 tegn i lange stier.
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = "$env:SystemDrive\tkb" }
