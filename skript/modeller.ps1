# Henter modellene som pakkes i installereren til models\pakke\.
#   -Liten   bare den flerspråklige modellen, ikke NB-Whisper (1,1 GB mindre)
param([switch]$Liten)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$ut = Join-Path (Split-Path $PSScriptRoot) 'models\pakke'
New-Item -ItemType Directory -Force $ut | Out-Null
$hf = 'https://huggingface.co'
$so = 'https://github.com/k2-fsa/sherpa-onnx/releases/download'
$filer = @(
    @('whisper-large-v3-turbo-q5_0.bin', "$hf/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin", '394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2'),
    @('nb-whisper-large-q5_0.bin', "$hf/NbAiLab/nb-whisper-large/resolve/main/ggml-model-q5_0.bin", 'feb5951ae694a62cfeb81fb501f6cfa8cc50d96bcddb1e4e8215f7006bac23a2'),
    @('silero-vad.bin', "$hf/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin", '29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf'),
    @('talere-stemme.onnx', "$so/speaker-recongition-models/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx", '53cab20ba8f2eb2f6e2d89ecc18e88ef3222169b61b4419cbc13666744a4574b')
)
function Get-Modell($Sti, $Url, $Sha) {
    if (Test-Path $Sti) { return }
    Write-Host "Henter $(Split-Path $Sti -Leaf)"
    foreach ($i in 1..20) {
        & curl.exe -sSfL -C - -o "$Sti.part" $Url
        if ($LASTEXITCODE -eq 0) { break }
        Start-Sleep 3
    }
    if ((Get-FileHash "$Sti.part" -Algorithm SHA256).Hash -ne $Sha) { throw "Kontrollsummen for $Sti stemmer ikke" }
    Move-Item "$Sti.part" $Sti
}
# NB-modellen lagres utenfor pakkemappen, så den lille installereren ikke får den med.
$lager = Split-Path $ut
foreach ($f in $filer) {
    if ($Liten -and $f[0] -like 'nb-*') { continue }
    if ($f[0] -like 'nb-*') { Get-Modell (Join-Path $lager $f[0]) $f[1] $f[2]; continue }
    Get-Modell (Join-Path $ut $f[0]) $f[1] $f[2]
}
$nb = Join-Path $ut 'nb-whisper-large-q5_0.bin'
if ($Liten) { Remove-Item $nb -ErrorAction SilentlyContinue }
elseif (-not (Test-Path $nb)) { New-Item -ItemType HardLink -Path $nb -Target (Join-Path $lager 'nb-whisper-large-q5_0.bin') | Out-Null }

$seg = Join-Path $ut 'talere-segmentering.onnx'
if (-not (Test-Path $seg)) {
    $tmp = Join-Path (Split-Path $ut) 'segmentering'
    New-Item -ItemType Directory -Force $tmp | Out-Null
    & curl.exe -sSfL -o "$tmp\s.tar.bz2" "$so/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2"
    & "$env:SystemRoot\System32\tar.exe" -xjf "$tmp\s.tar.bz2" -C $tmp
    $m = "$tmp\sherpa-onnx-pyannote-segmentation-3-0\model.onnx"
    if ((Get-FileHash $m -Algorithm SHA256).Hash -ne '220ad67ca923bef2fa91f2390c786097bf305bceb5e261d4af67b38e938e1079') { throw 'Kontrollsummen for segmenteringsmodellen stemmer ikke' }
    Move-Item $m $seg
    Remove-Item -Recurse $tmp
}
