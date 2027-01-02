# Models and catalog

Models unifies local speech models and cloud text-model connections on one page: the five curated pinned local speech models (`Qwen3-ASR 0.6B`, `Qwen3-ASR 1.7B`, `SenseVoice Small`, `Parakeet TDT 0.6B v2`, and `Nemotron 3.5 Streaming 0.6B`) split into **Speech Models · On this Mac** (installed) and **Speech Models · Available to download** (not installed or corrupted) with benchmarked Quality and Speed bars where available plus iconized Size readouts, alongside **Text Models · Cloud BYOK** for managing cloud BYOK endpoints (OpenRouter first-class preset, OpenAI, DeepSeek, Gemini, Custom OpenAI-Compatible, and Anthropic).

## Sub-features

- `models-catalog-display` lists all five curated models split into `Speech Models · On this Mac` and `Speech Models · Available to download` even on an empty Mac, alongside `Text Models · Cloud BYOK`. Compare Quality, Speed, Size, license, Live Preview support and scoped local Apple Silicon test results.
- `models-switch-active` switches the active speech engine across any installed catalog models and persists `selected_model_id`.
- `models-cli-sha256` verifies exact byte length and SHA-256 digests of all five pinned GGUF models on disk via `--check-catalog`.
- `models-acquisition` downloads, cancels, retries and removes only managed copies, moving verified models cleanly between `Speech Models · Available to download` and `Speech Models · On this Mac`.

## How to get to it (user POV)

- Choose `Models` in the left navigation rail. In `Voice Input`, use `Download Speech Model` before the first installation or `Compare and Download Models…` at the end of `Speech model`. In `Smart Organization`, click `Add Text Model →`, `Switch Model →`, or inline `Configure`. These open Models without starting a transfer.
- Choose `Use Model` on a non-active model row under `Speech Models · On this Mac` to switch engines, `Download` under `Speech Models · Available to download` to acquire a model, or `Redownload` to refresh an installed copy. Only managed copies offer `Uninstall` (AX name `Uninstall <model>`), which opens an inline confirmation card showing freed disk space before `Confirm Uninstall` or `Cancel`.
- Under `Text Models · Cloud BYOK`, click `Add Connection` or open `Manage…` on a saved row.
- Run `ChimeIn --check-catalog` in a terminal to verify exact SHA-256 digests across all five curated models.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.
- No dictation session is currently active.

- **Open Models tab.** Click `AXButton (Models)` by its fresh `element_token`. Verify the speech sections (`Speech Models · On this Mac` and `Speech Models · Available to download`) plus `Text Models · Cloud BYOK` (with no Ollama creation/preset option, while any legacy `local_ollama` row remains visible if preloaded) and `AXButton (Add Connection)`. Cached models (`Qwen3-ASR 0.6B` `850 MB · Apache-2.0`, `Nemotron 3.5 Streaming 0.6B` `751 MB · OpenMDW-1.1`) appear under `Speech Models · On this Mac` reporting `"Installed · Shared local cache"` (or `"Installed · Managed locally"`), while missing models (`Qwen3-ASR 1.7B` `2.19 GB · Apache-2.0`, `SenseVoice Small` `253 MB · FunASR License v1.1`, `Parakeet TDT 0.6B v2` `730 MB · CC-BY-4.0`) appear under `Speech Models · Available to download` with `Download`. Capture `$RUN_DIR/artifacts/models-and-catalog/models-initial.png`.
- **Compare and acquire.** At 480×420, 560 and 700 pt in both languages and appearances, check that Nemotron displays the waveform `Live Preview` badge and Qwen3-ASR 0.6B displays the non-waveform `Live Preview` badge (no `No Live Preview` noise on batch-only models), every row displays aligned visual Quality and Speed comparison bars plus iconized size (reflecting 20 mixed ZH–EN + 6 technical sentences for multilingual models and 12 English sentences for Parakeet), and narrow windows wrap and scroll without clipping. From a Qwen-only fixture, choose the comparison menu item. Verify no request before `Download`, `Cancel` during transfer and `Retry Download` on the affected row after failure. After successful verification the newly downloaded model appears under `On this Mac` while Qwen stays active until `Use Model`.
- **Switch active model.** Click `AXButton (Use Model)` on a non-active installed row. Wait until `chimein.log` appends a new `chimein: loaded model=` line for the target model (~1–2 s on Metal) and re-read `get_window_state`. The target row now displays a checkmark and `AXStaticText (Active)` and the previous row displays `AXButton (Use Model)`. Capture `$RUN_DIR/artifacts/models-and-catalog/models-switched.png`.
- **Cross-check on disk.** Read `"$RUN_DIR/data/preferences.json"` and confirm `"selected_model_id"` matches the newly active model (`qwen3-asr-0.6b`, `qwen3-asr-1.7b`, `sensevoice-small`, `parakeet-tdt-0.6b-v2`, or `nemotron-3.5-streaming-0.6b`).
- **Verify SHA-256 catalog CLI.** Run `.agents/skills/verify-chimein/scripts/verify-chimein.sh cli "$RUN_DIR" --check-catalog` and save stdout to `$RUN_DIR/artifacts/models-and-catalog/check-catalog.log`. Exit code is `0` and all five curated IDs are listed with `OK ... (SHA-256 verified)` for present copies, `MISS` for uninstalled ones, and `FAIL` for corrupted copies.

- **Drive all case IDs.** Run `python3 "$VERIFY/scripts/cases.py" models-and-catalog` or select any ID above in the [case matrix](../cases.csv). Follow [fixture setup, evidence and teardown](../RUNBOOK.md) for **every** row of this feature, including failure paths.

## Gotchas

- Reserve `Download` for the acquisition fixtures, as curated GGUF weights range from 253 MB (`SenseVoice Small`) to 2.19 GB (`Qwen3-ASR 1.7B`).
- `Uninstall` only deletes canonicalized files and partial/temp artifacts strictly inside `$CHIMEIN_DATA_DIR/models/<id>/`; it rejects symlinks or path traversal and never deletes shared weights inside `~/.cache/huggingface/hub/`.
- Uninstalling an active managed model unloads the transcribe worker before removing files, then switches to the preferred remaining installed model or cleanly transitions to an unselected/not-installed state.
- A worker load log alone cannot prove selection. Verify `Active` and `preferences.json` together. On a failed load or preference save, confirm the former model and preview setting survive, then retry.
