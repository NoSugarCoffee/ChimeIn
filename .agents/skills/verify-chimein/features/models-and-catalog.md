# Models and catalog

Models lets a user inspect the pinned local speech models (`Qwen3-ASR 0.6B` and `Nemotron 3.5 Streaming 0.6B`), confirm reuse of verified local HuggingFace cache weights, switch the active speech model, and verify cryptographic integrity via `--check-catalog`.

## Sub-features

- `models-catalog-display` lists both models even on an empty Mac. Compare size, license, use case, preview support and mixed Chinese–English test results.
- `models-switch-active` switches the active speech engine between Qwen3-ASR 0.6B and Nemotron 3.5 Streaming 0.6B and persists `selected_model_id`.
- `models-cli-sha256` verifies exact byte length and SHA-256 digests of both pinned GGUF models on disk via `--check-catalog`.
- `models-acquisition` downloads, cancels, retries and removes only managed copies.

## How to get to it (user POV)

- Choose `Models` in the left navigation rail. In Dictation, use `Download Speech Model` before the first installation or `Compare and Download Models…` at the end of `Speech model`. These open the catalog without starting a transfer.
- Choose `Use Model` on a non-active model card to switch engines, or `Download` / `Redownload` to manage copies. Only managed copies offer `Remove`.
- Run `ChimeIn --check-catalog` in a terminal to verify exact SHA-256 digests.

## Driving it with verify-chimein & cua-driver

Preconditions:

- `verify-chimein.sh doctor "$RUN_DIR"` reports `DOCTOR OK`.
- No dictation session is currently active.

- **Open Models tab.** Click `AXButton (Models)` by its fresh `element_token`. Both `"Qwen3-ASR 0.6B (Batch)"` (`850 MB · Apache-2.0`) and `"Nemotron 3.5 Streaming 0.6B"` (`751 MB · NVIDIA Open Model`) cards appear, each reporting `"Installed · Shared local cache"` (or `"Installed · Managed locally"`). Capture `$RUN_DIR/artifacts/models-and-catalog/models-initial.png`.
- **Compare and acquire.** At 560 and 700 pt in both languages and appearances, check that only Nemotron advertises Live Preview. The two-speaker test covers 20 mixed sentences. Qwen kept 33 of 39 English words and Nemotron 14, not overall accuracy scores. From a Qwen-only fixture, choose the comparison menu item. Verify no request before `Download`, `Cancel` during transfer and `Retry Download` on the affected row after failure. After successful verification Qwen stays active until `Use Model`.
- **Switch active model.** Click `AXButton (Use Model)` on the non-active card. Wait until `chimein.log` appends a new `chimein: loaded model=` line for the target model (~1–2 s on Metal) and re-read `get_window_state`. The target card now displays a checkmark and `AXStaticText (Active)` and the previous card displays `AXButton (Use Model)`. Capture `$RUN_DIR/artifacts/models-and-catalog/models-switched.png`.
- **Cross-check on disk.** Read `"$RUN_DIR/data/preferences.json"` and confirm `"selected_model_id"` matches the newly active model (`nemotron-3.5-streaming-0.6b` or `qwen3-asr-0.6b`).
- **Verify SHA-256 catalog CLI.** Run `.agents/skills/verify-chimein/scripts/verify-chimein.sh cli "$RUN_DIR" --check-catalog` and save stdout to `$RUN_DIR/artifacts/models-and-catalog/check-catalog.log`. Exit code is `0` and both `qwen3-asr-0.6b` and `nemotron-3.5-streaming-0.6b` report `OK ... (SHA-256 verified)`.

- **Drive all case IDs.** Run `python3 "$VERIFY/scripts/cases.py" models-and-catalog` or select any ID above in the [case matrix](../cases.csv). Follow [fixture setup, evidence and teardown](../RUNBOOK.md) for **every** row of this feature, including failure paths.

## Gotchas

- Reserve `Download` for the acquisition fixtures, as each GGUF weight is 751–850 MB.
- `Remove` only deletes copies under `$CHIMEIN_DATA_DIR/models`; it never deletes shared weights inside `~/.cache/huggingface/hub/`.
- A worker load log alone cannot prove selection. Verify `Active` and `preferences.json` together. On a failed load or preference save, confirm the former model and preview setting survive, then retry.
