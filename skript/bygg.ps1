# Bygger installereren: .\skript\bygg.ps1
#   -Liten   uten NB-Whisper: ca. 0,7 GB i stedet for 1,7 GB, litt svakere på norsk
param([switch]$Liten)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\miljo.ps1"
& "$PSScriptRoot\modeller.ps1" -Liten:$Liten
Push-Location (Join-Path (Split-Path $PSScriptRoot) 'src-tauri')
try {
    & npx.cmd --yes '@tauri-apps/cli@2' build --features vulkan
    if ($LASTEXITCODE -ne 0) { throw 'Byggingen feilet' }
} finally { Pop-Location }
$ut = New-Item -ItemType Directory -Force (Join-Path (Split-Path $PSScriptRoot) 'installer')
$navn = if ($Liten) { 'Transkribatoren-liten-setup.exe' } else { 'Transkribatoren-setup.exe' }
Get-ChildItem "$env:CARGO_TARGET_DIR\release\bundle\nsis\*-setup.exe" | Sort-Object LastWriteTime | Select-Object -Last 1 | Copy-Item -Destination (Join-Path $ut $navn)
Get-ChildItem $ut | Select-Object FullName, @{ n = 'MB'; e = { [int]($_.Length / 1MB) } }
