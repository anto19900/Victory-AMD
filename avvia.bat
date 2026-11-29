@echo off
rem ===========================================================================
rem  avvia.bat - avvio rapido di VIctory-AMD (AMD FSR 4.1.1 su Radeon).
rem
rem  Doppio clic. La prima volta:
rem   1. trova victory.exe (accanto a questo file, oppure in VIctory-AMD\target\release);
rem      se manca e Rust e' installato lo compila da solo (qualche minuto);
rem   2. chiede dov'e' game_scarlett_master.exe (il TUO dump) e lo ricorda;
rem   3. victory.exe chiede una volta di scaricare le DLL firmate AMD (circa 60 MB).
rem  Le volte successive parte subito.
rem
rem  Opzioni (passate a "victory.exe play"):
rem    avvia.bat --dlss balanced      modalita' FSR 4: quality, balanced, performance, ultraperformance
rem    avvia.bat --framegen 2         frame generation AMD (FSR 4 se la scheda la supporta, altrimenti FSR 3.1)
rem    avvia.bat --series-s           profilo Series S (piu' leggero)
rem    avvia.bat --upscaler dlss      DLSS invece di FSR (schede NVIDIA)
rem    avvia.bat /gioco               scegli di nuovo il file del gioco
rem ===========================================================================
setlocal EnableExtensions
set "HERE=%~dp0"
set "SAVED=%LOCALAPPDATA%\victory\avvia-gioco.txt"

rem --- 1. victory.exe ---------------------------------------------------------
set "VICTORY="
if exist "%HERE%victory.exe" set "VICTORY=%HERE%victory.exe"
if not defined VICTORY if exist "%HERE%VIctory-AMD\target\release\victory.exe" set "VICTORY=%HERE%VIctory-AMD\target\release\victory.exe"
if not defined VICTORY (
  if exist "%HERE%VIctory-AMD\Cargo.toml" (
    where cargo >nul 2>nul
    if not errorlevel 1 (
      echo victory.exe non trovato: lo compilo da VIctory-AMD ^(serve qualche minuto^)...
      pushd "%HERE%VIctory-AMD"
      cargo build --release --locked -p victory
      popd
      if exist "%HERE%VIctory-AMD\target\release\victory.exe" set "VICTORY=%HERE%VIctory-AMD\target\release\victory.exe"
    )
  )
)
if not defined VICTORY (
  echo.
  echo Non trovo victory.exe.
  echo  - Scaricalo gia' compilato: GitHub, scheda "Actions", workflow "VIctory-AMD",
  echo    ultima esecuzione riuscita, artefatto "victory-amd-windows". Estrai lo zip
  echo    in questa cartella.
  echo  - Oppure installa Rust ^(https://rustup.rs^) e i Visual Studio Build Tools
  echo    ^("Desktop development with C++"^) e rilancia avvia.bat: lo compila da solo.
  echo.
  pause
  exit /b 1
)

rem --- 2. il gioco --------------------------------------------------------------
set "GAME="
if /i "%~1"=="/gioco" del "%SAVED%" >nul 2>nul
if exist "%SAVED%" set /p GAME=<"%SAVED%"
if defined GAME if not exist "%GAME%" set "GAME="
if not defined GAME if exist "%HERE%game_scarlett_master.exe" set "GAME=%HERE%game_scarlett_master.exe"
if not defined GAME (
  echo Scegli game_scarlett_master.exe nella cartella del tuo dump del gioco...
  for /f "usebackq delims=" %%G in (`powershell -NoProfile -STA -Command "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = 'Scegli game_scarlett_master.exe'; $d.Filter = 'Gioco (game_scarlett_master.exe)|game_scarlett_master.exe|Eseguibili (*.exe)|*.exe'; if ($d.ShowDialog() -eq 'OK') { $d.FileName }"`) do set "GAME=%%G"
)
if not defined GAME (
  echo Nessun file scelto.
  pause
  exit /b 1
)
if not exist "%LOCALAPPDATA%\victory" mkdir "%LOCALAPPDATA%\victory"
> "%SAVED%" echo %GAME%

rem --- 3. avvio -----------------------------------------------------------------
rem Gli argomenti vanno a victory.exe cosi' come sono scritti (%* non spezza "NOME=valore",
rem mentre %1 con shift divideva sul segno =), tolto un eventuale /gioco.
set "ARGS=%*"
if defined ARGS set "ARGS=%ARGS:/gioco=%"
if defined ARGS set "ARGS= %ARGS%"
echo.
echo Gioco:   %GAME%
echo Avvio:   "%VICTORY%" play "%GAME%"%ARGS%
echo          ^(su una Radeon "auto" = AMD FSR 4.1.1; F1 nel gioco apre il menu^)
echo.
"%VICTORY%" play "%GAME%"%ARGS%
set "CODE=%ERRORLEVEL%"
if not "%CODE%"=="0" (
  echo.
  echo Il gioco si e' chiuso con il codice %CODE%. I log sono in %LOCALAPPDATA%\victory\logs
  pause
)
exit /b %CODE%
