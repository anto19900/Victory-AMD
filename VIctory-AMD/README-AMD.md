# VIctory-AMD — AMD FSR 4.1.1 per Radeon RX 7900 XT / XTX

Questa cartella è una copia di
[trustno1-coder/VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA)
(GPL-3.0-or-later, vedi `LICENSE`), migliorata per le schede **AMD Radeon**
con l'upscaling **AMD FSR 4.1.1** (l'upscaler ML del FidelityFX SDK).

> Nota sulla scheda: una "RX 7950 XT" non esiste. Questa guida presume una
> **Radeon RX 7900 XT o XTX** (RDNA 3, Navi 31). Vale anche per RX 9070 /
> 9060 (RDNA 4) e, con il modello INT8, per RX 7000 e RX 6000 in genere.

## Cosa cambia rispetto all'originale

| | VIctory-NVIDIA | VIctory-AMD |
| --- | --- | --- |
| Upscaling su Radeon | nessuno (il gioco su Series X **richiede** DLSS) | **AMD FSR 4.1.1**, attivo in automatico su ogni Radeon RX |
| Versione FSR | quella che sceglie l'SDK (non fissata) | **4.1.1 fissata** (`ffxOverrideVersion`), con fallback alla 4.x più recente |
| DLL dell'upscaler | da copiare a mano | scaricata e verificata (SHA-256 + firma AMD) da `victory get-fsr` / `Get-AMD-FSR.cmd` |
| Upscaling FSR 4 su Series X | scartato da `upscaler_mode` (bug: nessuna dispatch arrivava all'upscaler) | funziona alla modalità scelta |
| Modalità FSR 4 | sempre *quality* | quality, balanced, performance, ultra performance (riga DLSS / `--dlss`) |
| Frame generation senza i provider ML 4.0.2 | spenta | **FSR 3.1** frame generation dello stesso SDK |
| Nitidezza | quella del gioco | F1 → *FSR 4 SHARPNESS* o `VICTORY_FSR_SHARPNESS` |

### Le librerie AMD

Le DLL sono di AMD e non sono nel repository: vengono scaricate dal GitHub
ufficiale di AMD
([GPUOpen-LibrariesAndSDKs/FidelityFX-SDK](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK)),
controllate con lo SHA-256 della copia testata e caricate solo con la firma
valida di AMD.

| File | Release SDK | Contenuto | SHA-256 |
| --- | --- | --- | --- |
| `amd_fidelityfx_upscaler_dx12.dll` | **v2.3.0** | **FSR Upscaling 4.1.1** (file 4.1.1.2740, provider FSR4 FP8 e INT8) | `D0DCCCC7…F2C9FB46` |
| `amd_fidelityfx_loader_dx12.dll` | v2.4.0 | loader dell'API FidelityFX | `E2191D3C…3B021ECB` |
| `amd_fidelityfx_framegeneration_dx12.dll` | v2.4.0 | FSR 3.1.7 e FSR 4.0.2 (ML) frame generation | `E6843252…44577BB6` |

FSR 4.1.1 è uscito il 24/06/2026 ed è contenuto nell'SDK v2.3.0; l'SDK v2.4.0
porta già la 4.1.2. Per usare la 4.1.2: `Get-AMD-FSR.cmd -UpscalerTag v2.4.0`
e `--set VICTORY_FSR_UPSCALER_VERSION=4.1.2`.

Secondo la documentazione AMD (tabella delle prestazioni di FSR 4.1.x), una
RX 7900 XTX esegue il modello INT8 a 3840x2160 in circa 3,1 ms per frame.

## Come si usa

1. Compila (su Windows, con Rust 1.98.1 e i Build Tools di Visual Studio):
   ```
   cd VIctory-AMD
   cargo build --release --locked -p victory
   ```
   L'eseguibile è `target\release\victory.exe`.
2. Copia `victory.exe` e `Play-AMD.cmd` accanto al tuo dump del gioco
   (`game_scarlett_master.exe`, build Xbox Series v1.0.2.1).
3. Doppio clic su `Play-AMD.cmd`. Al primo avvio chiede una volta sola se
   scaricare le DLL di AMD (circa 60 MB). Oppure prima: `victory.exe get-fsr`.

Su una Radeon basta anche `victory.exe play`: con `--upscaler auto` (il
default) FSR 4.1.1 viene scelto da solo.

### Opzioni

| Opzione | Effetto |
| --- | --- |
| `--upscaler auto\|fsr4\|dlss` | chi fa l'upscaling (auto: FSR 4.1.1 su Radeon, DLSS altrove) |
| `--dlss quality\|balanced\|performance\|ultraperformance\|dlaa` | modalità di FSR 4 (stessi rapporti di DLSS) |
| `--framegen 2` | frame generation AMD (FSR 4 se la scheda ha i provider ML, altrimenti FSR 3.1) |
| `--set VICTORY_FSR_UPSCALER_VERSION=4.1.1` | provider da fissare (`default` = scelta dell'SDK) |
| `--set VICTORY_FSR_SHARPNESS=0.5` | nitidezza RCAS (0 = spenta, fino a 1) |

Nel menu **F1**: *UPSCALER* (AUTO / AMD FSR 4.1.1 / NVIDIA DLSS), la riga
*DLSS* imposta la modalità anche per FSR 4, *FSR 4 SHARPNESS*. Si applicano al
riavvio successivo (*SAVE AND RESTART*).

### Verificare che giri FSR 4.1.1

La finestra all'avvio mostra
`upscaling      AMD FSR 4.1.1 (PC FidelityFX upscaler, quality mode)`, e il
log (`%LOCALAPPDATA%\victory\logs\`) contiene
`AMD FSR upscaling: provider 4.1.1 pinned for every context` e
`the title's upscaler runs on FSR 4.1.1`. Se la scheda non offre la 4.1.1 il
log lo dice ed elenca i provider disponibili.

## File modificati

- `scripts/get-amd-fsr.ps1`, `Get-AMD-FSR.cmd`: scarica anche l'upscaler FSR 4.1.1 (SDK v2.3.0).
- `crates/victory-hle/src/modules/fidelityfx/pc.rs`: provider 4.1.1 fissato, verifica della versione attiva, nitidezza, test.
- `crates/victory-hle/src/modules/fidelityfx.rs`: `PC_FSR_VERSION`, `pc_version()`.
- `apps/victory/src/play.rs`: `--upscaler`, riconoscimento Radeon, download/offerta di FSR 4.1.1, modalità FSR 4, test.
- `apps/victory/src/run.rs`: FSR 4 PC conta come upscaler a dimensione libera (fix Series X), messaggio di avvio.
- `crates/victory-gpu/src/streamline/fsr.rs`: fallback a FSR 3.1 frame generation.
- `crates/victory-gpu/src/host/menu.rs`: voci F1 *UPSCALER* e *FSR 4 SHARPNESS*.
- `Play-AMD.cmd`: avvio rapido con FSR 4.1.1.

## Limiti onesti

- Le modifiche sono state compilate per `x86_64-pc-windows-msvc` (`cargo
  clippy --all-targets`, nessun nuovo warning), ma **non sono state provate su
  una Radeon reale** né i test sono stati eseguiti (servono Windows e la GPU).
  Prima prova: leggi il log come indicato sopra.
- Su Series S e con DLAA valgono gli stessi limiti di memoria del gioco
  descritti nel README originale.
- Il progetto resta "Rule #1": nessun file del gioco va mai nel repository.
