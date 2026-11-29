@echo off
rem Downloads the AMD files FSR needs from AMD's own GitHub (the FidelityFX SDK) and puts them where the
rem launcher looks for them (amd-sdk\ in this folder): AMD FSR 4.1.1 upscaling (SDK v2.3.0, about 28 MB)
rem and FSR frame generation (SDK v2.4.0, about 30 MB). Run it once. They are AMD's files under AMD's
rem licence, which is saved beside them; this repository does not contain them.
rem   Get-AMD-FSR.cmd -UpscalerTag v2.4.0   FSR 4.1.2 instead of 4.1.1
rem   Get-AMD-FSR.cmd -NoUpscaler           frame generation files only
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\get-amd-fsr.ps1" %*
echo.
pause
