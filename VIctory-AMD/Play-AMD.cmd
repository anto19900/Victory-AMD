@echo off
rem VIctory-AMD: starts the game with AMD FSR 4.1.1 upscaling (Radeon RX 7900 XT / XTX and other RDNA 2-4 cards).
rem Put this file and victory.exe next to game_scarlett_master.exe, then double click. ASCII only.
rem   Play-AMD.cmd                          FSR 4.1.1, quality mode, no frame generation
rem   Play-AMD.cmd --dlss balanced          another FSR 4 mode (quality, balanced, performance, ultraperformance)
rem   Play-AMD.cmd --framegen 2             with AMD frame generation (FSR 4 where the card has it, else FSR 3.1)
rem The first start asks once to download AMD's signed FidelityFX DLLs (about 60 MB) from AMD's GitHub.
setlocal
set "EXE=%~dp0victory.exe"
if not exist "%EXE%" set "EXE=%~dp0target\release\victory.exe"
if not exist "%EXE%" (
  echo Not found: victory.exe next to this file or in target\release.
  pause
  exit /b 1
)
"%EXE%" play --upscaler fsr4 %*
echo.
pause
