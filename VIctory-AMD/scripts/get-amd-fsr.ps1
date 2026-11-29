# Fetches the AMD files FSR needs from AMD's own GitHub (the FidelityFX SDK,
# GPUOpen-LibrariesAndSDKs/FidelityFX-SDK) into a fidelityfx folder: by default amd-sdk\FidelityFX\bin here
# (git-ignored), where scripts\play-foxhound.ps1 looks for them; `victory get-fsr` names one under
# %LOCALAPPDATA%\victory. They are AMD's, under AMD's licence (saved beside them: read it); this repository does
# not carry them, so each person gets them from AMD directly. Each file is checked against the SHA-256 of the
# copy this fork was tested with, and the game loads them only with AMD's valid signature.
#
# - FSR 3 / FSR 4 frame generation: amd_fidelityfx_loader_dx12.dll and amd_fidelityfx_framegeneration_dx12.dll
#   of SDK $Tag (about 30 MB).
# - AMD FSR 4.1.1 upscaling (the ML upscaler, "FSR 4"): amd_fidelityfx_upscaler_dx12.dll of SDK $UpscalerTag
#   (v2.3.0 is the SDK release that ships FSR Upscaling 4.1.1; about 28 MB). FSR 4.1.1 runs on Radeon RX 9000
#   (RDNA 4, FP8 model) and, through AMD's INT8 model, on Radeon RX 7000 (RDNA 3: RX 7900 XTX / XT / GRE ...)
#   and RX 6000 (RDNA 2). `-UpscalerTag v2.4.0` takes FSR 4.1.2 instead; `-NoUpscaler` leaves it out.
param(
    [string]$Tag = 'v2.4.0',
    [string]$UpscalerTag = 'v2.3.0',
    [switch]$NoUpscaler,
    [string]$To = ''
)
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$bin = if ($To) { $To } else { Join-Path (Resolve-Path (Join-Path $PSScriptRoot '..')).Path 'amd-sdk\FidelityFX\bin' }

# What the game loads, and the SHA-256 of the copies tested, by SDK release.
$known = @{
    'v2.4.0' = [ordered]@{
        'amd_fidelityfx_loader_dx12.dll'          = 'E2191D3C0828BE45EB8AFFD4E3EC0378F2293ADC345B772A7170EDCF3B021ECB'
        'amd_fidelityfx_framegeneration_dx12.dll' = 'E6843252F58B0341A0D80F6A20BC0D840643EE95BC48C22CAC08745344577BB6'
        # FSR Upscaling 4.1.2 (file version 4.1.2.4555).
        'amd_fidelityfx_upscaler_dx12.dll'        = 'AAD4FCCCCB29084A655F9A4F9F613BD22C8C03FB4A0F8840148CC6543B4CCACE'
    }
    'v2.3.0' = [ordered]@{
        # FSR Upscaling 4.1.1 (file version 4.1.1.2740), released by AMD on 2026-06-24.
        'amd_fidelityfx_upscaler_dx12.dll'        = 'D0DCCCC74A43C44BA435B7A369B456E0970D8A4464E4BD683119B374F2C9FB46'
    }
}

function Get-File([string]$Url, [string]$To) {
    New-Item -ItemType Directory -Force (Split-Path $To) | Out-Null
    $part = "$To.part"
    if (Get-Command curl.exe -ErrorAction SilentlyContinue) {
        & curl.exe --location --fail --silent --show-error --progress-bar --output $part $Url
        if ($LASTEXITCODE -ne 0) { Remove-Item $part -ErrorAction SilentlyContinue; throw "could not get $Url" }
    } else {
        Invoke-WebRequest -Uri $Url -OutFile $part -UseBasicParsing -ErrorAction Stop
    }
    $part
}

function Get-Signed([string]$Release, [string]$Name, [string]$Hash) {
    $to = Join-Path $bin $Name
    if ((Test-Path $to) -and (Get-FileHash $to -Algorithm SHA256).Hash -eq $Hash) {
        Write-Host "  $Name already there"
        return
    }
    $url = "https://raw.githubusercontent.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/$Release/Kits/FidelityFX/signedbin/$Name"
    $part = Get-File $url $to
    $got = (Get-FileHash $part -Algorithm SHA256).Hash
    if ($got -ne $Hash) {
        Remove-Item $part -Force
        throw "$Name ($Release) is not the file this build was tested with (SHA-256 $got); not kept"
    }
    Move-Item $part $to -Force
    $len = (Get-Item $to).Length
    Write-Host ("  {0}  {1}  ({2})" -f $Name, $(if ($len -ge 1MB) { '{0:N1} MB' -f ($len / 1MB) } else { '{0:N0} KB' -f ($len / 1KB) }), $Release)
}

foreach ($release in @($Tag) + $(if ($NoUpscaler) { @() } else { @($UpscalerTag) })) {
    if (-not $known.ContainsKey($release)) { throw "no tested files are known for FidelityFX SDK $release" }
}

Write-Host "AMD FSR (FidelityFX SDK), from github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK:"
New-Item -ItemType Directory -Force $bin | Out-Null
Write-Host " frame generation (SDK $Tag, about 30 MB):"
foreach ($name in 'amd_fidelityfx_loader_dx12.dll', 'amd_fidelityfx_framegeneration_dx12.dll') {
    Get-Signed $Tag $name $known[$Tag][$name]
}
if (-not $NoUpscaler) {
    $up = 'amd_fidelityfx_upscaler_dx12.dll'
    if (-not $known[$UpscalerTag].Contains($up)) { throw "FidelityFX SDK $UpscalerTag has no tested $up" }
    $label = if ($UpscalerTag -eq 'v2.3.0') { 'FSR 4.1.1' } elseif ($UpscalerTag -eq 'v2.4.0') { 'FSR 4.1.2' } else { 'FSR 4' }
    Write-Host " upscaling, $label (SDK $UpscalerTag, about 28-55 MB):"
    Get-Signed $UpscalerTag $up $known[$UpscalerTag][$up]
}
try {
    $lic = Get-File "https://raw.githubusercontent.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/$Tag/Kits/FidelityFX/docs/license.md" (Join-Path $bin 'amd-fidelityfx-license.md')
    Move-Item $lic (Join-Path $bin 'amd-fidelityfx-license.md') -Force
    Write-Host "  licence: $(Join-Path $bin 'amd-fidelityfx-license.md')"
} catch { Write-Host "  (AMD's licence text could not be fetched: $($_.Exception.Message))" }
Write-Host ''
Write-Host 'Done. They are used from the next start.'
