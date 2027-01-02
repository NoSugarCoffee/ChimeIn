# Running a verification case

Start from the repository root. Set `VERIFY=.agents/skills/verify-chimein` and `V="$VERIFY/scripts/verify-chimein.sh"`. Use `python3 "$VERIFY/scripts/cases.py" U043` for one case, a sub-feature ID for a sequence, or a feature file stem for the whole chapter. The [matrix](cases.csv) supplies the action, expected outcome, and related acceptance gate. The gate has its own run counts and additional conditions. Run each row from its named starting state. A setup action never supplies evidence for another row.

**Isolation.** Use a disposable macOS guest with no accounts or real data, the app built from the recorded commit, synthetic documents, empty clipboard except a known sentinel, and a snapshot for rollback. Run offline except for explicit model acquisition. A data directory alone does not isolate Keychain, permissions, global keys, pasteboard or input methods. Never run on an occupied desktop. Agent cases use the AX commands in [Drive](SKILL.md#drive) in that guest. Human cases require a dedicated tester or a controlled failure fixture. No real keys, user conversations, shells, global permission resets or audio uploads. If the required host, sensor, fault, grant, timing or model is unavailable, record **blocked** with the exact missing condition.

## Execution and evidence

1. Use `RUN_DIR=$(mktemp -d /tmp/chimein-verify-XXXXXXXX)`. For Ready, run `"$V" launch "$RUN_DIR"` and `"$V" doctor "$RUN_DIR"`. Record PID, SESSION and WID from WINDOW_ID. Missing uses the separate window-only commands below. For a relaunch quit the owned app, confirm exit and archive its log before reusing this same directory. Acquire fresh IDs.
2. For each case set `ID=U043` (substitute its ID) and `OUT="$RUN_DIR/artifacts/$ID"`. Run `mkdir -p "$OUT"`, `git rev-parse HEAD > "$OUT/commit"`, `shasum -a 256 apps/macos/out/ChimeIn.app/Contents/MacOS/chimein > "$OUT/binary.sha256"` and `python3 "$VERIFY/scripts/cases.py" "$ID" > "$OUT/case.txt"`. Include build log, guest OS, model, locale, fixture and repetition number. Use a new run for retries.
3. Query the owned window before each action. Resolve a fresh token by role, exact current label and enclosing row, never by the first repeated Off or Copy. Use `click` and `type_text` via the run's PID and session. Re-query owned modals and status menus. Replace $PID, $WID and $SESSION from doctor. For physical gestures the tester supplies the action. Record the actual action and timestamp in `action.txt`. Preserve before/after AX JSON and PNGs via `"$V" capture "$RUN_DIR" "$WID" "$OUT/after.png"`, plus HUD frames, slot timers, independent scratch buffer reads and redacted file comparisons as applicable. On permission/clipboard cases also compare guest state before and after. Capture only synthetic fields. Keep key values, raw authorization headers and real recordings out of artifacts.
4. Compare every clause in the expected result. Record actual observations, elapsed times, evidence filenames and pass/fail/blocked in `result.txt`. For CLI store command, exit code, stdout and stderr instead of AX. For simulations keep the test log under a separate `simulation/` directory. A simulated or blocked case cannot certify physical interaction. Safety expectations can expose product failures. Do not relax them or prefill candidate status.
5. Apply fixture cleanup, close guest dialogs, quit only the owned app and confirm exit. Use `"$V" cleanup "$RUN_DIR"` only for this run after confirming the PID is still owned or already gone. Verify artifacts survive, export only sanitized proof and revert the guest snapshot. Do this even on failure.

## Fixtures

| Fixture | Driver | Setup | Cleanup |
|---|---|---|---|
| Ready | agent | Both pinned weights verified, fresh English profile, Voice Input idle on Qwen, clipboard CI-SENTINEL | Quit and discard profile |
| Playing | agent | Ready, click Play Sample and act while the sample is playing | Cancel remaining playback |
| Recent | agent | Ready, finish Play Sample so the local Sample Transcript card is visible | Dismiss sample transcript |
| Pad | agent | Ready, enable Live Preview and open Practice from setup or Dictation Help. Enter AABB with caret after AA. For interruptions click its Try Sample and wait for marked text | Cancel playback and close Practice |
| Writing | agent | Ready, open Smart Organization (and Models for connections) with no profiles. For Add use the Local loopback URL with OpenAI-Compatible protocol, name A, model cedar-1, and blank Key unless overridden | Delete guest test rows |
| Dictionary | agent | Ready, open empty Dictionary. Unless cancelled confirm each new pair with Add | Remove only added entries |
| Changed | agent | Ready, record baseline sample. Add preferred Cedar alias Lisa and replay. Require Cedar instead of Lisa and visible original before proceeding | Remove Cedar and dismiss test results |
| Recorder | human | Ready on an idle guest. Select the keycap beside Push to talk or Hands-free dictation for each attempt. For a saved pair use Left Shift and Option+D respectively. Verify key presses and releases without starting dictation | Cancel editing, clear both in guest |
| Voice | human | Ready on dedicated guest with tester-approved access and physical input. Configure Left Shift Hold and Option+D Toggle. Focus scratch A with caret between AA and BB unless specified | Cancel, clear bindings, discard guest buffers |
| Dual | human | Voice, interrupt one hold by switching to empty chat B before completion, verify failed A. Obtain distinct success C by sample within 60 seconds of inspection. For changed result use Changed. For uncertainty use N019 | Dismiss both test results and discard both test chats |
| Devices | human | Voice with two distinguishable test inputs, then guest device simulator supporting removal or stalled frames | Stop input and revert guest devices |
| Grants | human | Fresh guest snapshot per state. Record OS microphone and Accessibility grants independently. Only tester grants or denies the specified access | Close System Settings and revert guest |
| Guest | human | Ready on disposable test machine with dedicated OS settings, disposable Keychain and synthetic profiles only | Remove fixture rows, close dialogs, roll back snapshot |
| Inline | human | Voice, install the packaged `ChimeIn.app` into `~/Library/Input Methods/ChimeIn.app` in guest, register via `ChimeInIME --register-input-source` or Cross-App Setup, and select `ChimeIn` (`茶米输入法`) in Keyboard Settings. Use marked-text capable scratch editor | Cancel composition, restore input source, and remove test copy from `~/Library/Input Methods/ChimeIn.app` |
| Batch | human | Guest with only verified Qwen and no streaming cache before launch | Discard isolated guest cache |
| BatchOnly | human | Guest with only one verified batch-only model such as Qwen3-ASR 1.7B, SenseVoice Small, or Parakeet, and neither Qwen3-ASR 0.6B nor Nemotron installed | Discard isolated guest cache |
| Missing | human | Empty guest model directories, use window-only startup below | Cancel transfers and discard guest volume |
| Managed | human | Missing, acquire managed copies using Download. For interruptions use a limited disposable volume or guest network simulator | Cancel transfers, discard guest volume |
| Local | agent | Writing, start local stub below, save profile A with OpenAI-Compatible on the exact printed loopback URL | Delete fixture profiles and stop stub |
| Remote | human | Voice with guest-only mock destination A, authorize all three for A unless overridden. Use test key only for keyed cases | Delete profiles, verify account removal, stop mock and revert guest |
| Delayed | human | Voice with controllable test editor. Pause before submit, after dispatch or during readback as specified below | Resume suspended fixture, close editor, discard guest |
| Fault | human | Guest with debugger and matching symbols. Enable only the named failure injection below | Resume, remove injected failure and discard guest |
| Harness | test | Run the named Rust tests from Automated checks below, using fake targets only | Save test output under simulation/ |
| Probe | cli | Packaged binaries and disposable run directory. Call the named helper with RUN_DIR. Use disposable guest weights for missing or corrupt cases | Preserve CLI logs then discard run data |

## Navigation smoke

In a separate Ready run, `python3 apps/macos/tests/first_dictation.py` also exercises the first sample and five-tab navigation. Never infer microphone, network or clipboard proof from that smoke.

With Ready showing Voice Input, run `python3 "$VERIFY/scripts/navigation.py" "$RUN_DIR" --disposable-guest` once. It runs doctor, clicks fresh English AX tokens for Smart Organization, Dictionary, Models, Permissions & Privacy and Voice Input and checks for a newly visible destination control each time. It saves before/after AX and screenshot pairs and an action receipt per ID. Use fresh output directories. Stop on ambiguous labels or missing tokens. Complete the other expectations in each row and inspect the images before reporting a pass. The CI driver test uses synthetic AX responses.

## Reproducible inputs and failure controls

- **Dictionary.** D007–010 use the exact four-line [import fixture](features/personal-dictionary.md). For D004–005 prepare a disposable guest test bundle with a locally synthesized phrase containing both developer names from that recipe and compare identical audio off/on/off. D015 uses an independent valid change after preview. Keep only synthetic files in the guest run directory and remove them after the final comparison. D016 uses a single TSV row, CanaryTerm followed by a tab and CanaryAlias. Run `cargo test --locked --release --bin chimein llm::dictionary_tests` in apps/macos for independent request-body assertions.
- **Speech.** Use the sample sentence from the [Dictation recipe](features/dictation-and-hud.md) as reference. For active speech use a tester speaking only the synthetic phrase. Record the unmodified transcript separately with writing off. For cross-chat trials use two independent, unsent empty scratch conversations in a test tenant or an offline two-field fixture. Compare both buffers, caret, focus and clipboard sentinel before and after. Repeat with identical empty content, with a shared reused field and after returning to A. Never send. Repeat with the gate's actual host if the first run used a fixture.
- **Text.** For R060 and R062 choose Simplified Chinese from `Target language` and check target_prompt in the stub. Use the exact correction, task list, names and negation inputs and expected strings from [the organizer test](../../../crates/chimein-core/src/writing.rs). For English use “Lisa have 2 APIs” → “Lisa has 2 APIs”. Translate “We should postpone the release, translate this.” to Simplified Chinese. Negative suffixes are “translate this”, “Please don't translate this” and “He literally said 'translate this'”. For M103–106 try “Why did it fail?”, “Tell Lisa to ship”, “Remind me at three” and quoted instructions within source text. Never connect to real services. If ASR did not produce the trigger text, record a precondition miss. Compare against the raw field. A sample cannot substitute for a genuine writing trigger.
- **Missing.** Run `"$V" launch "$RUN_DIR" --window-only` then `"$V" doctor "$RUN_DIR" --window-only`. This checks the owned window without claiming engine readiness. Wait for an explicit missing status. For corrupted weights truncate a *copy* on a guest volume before launch. For download cases use only approved pinned endpoints on the guest. Compare before/after SHA and byte count, cache ownership, selection and residual partial files. Simulate interruption by disconnecting the guest NIC mid-transfer. For invalid chunks use the isolated registry reader test separately if a test transport is unavailable.
- **Local and Remote.** Run `python3 "$VERIFY/scripts/mock-provider.py"` in the guest. Use name A, model cedar-1, the printed URL and blank key for local. For Remote map `cedar.test` to loopback **only inside the offline guest**, disable proxies and replace the host in the printed URL with cedar.test. Use OpenAI-Compatible so Smart Organization requires inline cloud consent. Set B to a second name and model. Require no external traffic. Never accept the default public endpoint. For each Test or inference compare the stub's count and classifications, including an unrelated preferred term CanaryTerm with alias CanaryAlias and an unrelated synthetic file name CanaryFile. Record disclosure as failure. For failure responses restart the stub on the same port with `--mode error`, `empty` or `timeout`. Confirm the fingerprint against provider debug name, trimmed URL without trailing slash and model joined by vertical bars plus the separate connection ID. For key cases a tester types disposable, non-credential marker text directly into the secure field. Confirm account presence or absence by service and ID only in guest Keychain Access. Compare replacement via the guest stub's key-change indicator. No keys in commands or logs.
- **Faults.** In a guest debug build with symbols, force failure at the return boundary of `keychain::set` or `write_clipboard` before a successful mutation, or feed `MicAccess::Unknown` to the read callback. For prefs use a directory at `$RUN_DIR/data/preferences.json.tmp`, remove the empty directory before retry. For TIS use a nonzero registration result. Keep debugger results separate from release proof. For delayed delivery pause the guest worker before returning a final, or delay the fixture's AX response until after submission. For a missing receipt suppress readback entirely and count insertions independently. For duplicate callbacks, invalid Unicode and stale tickets use the fake-host tests below. Never post events to a real terminal.
- **Agent automation.** Run `python3 "$VERIFY/scripts/cases.py" U125 --check-data "$RUN_DIR"` after the indicated action. Supported IDs are D002/D003/D009 (pack toggle and single-row import), U125–133 (independent toggles and language selection), U172/U178 (single-row dictionary), U137/U138/U144/U161–163/U206/U207 (revocation) and U196/U200/U204 (single grant for OpenAI-Compatible A). Keep the output beside the AX evidence. This read-only check alone cannot prove a click.

## Automated checks

The CI hygiene job runs the checker and negative fixtures. Core tests exercise independent grants, destination edits, both recovery deadlines and atomic dictionary failure. On a Mac with the pinned toolchain, run the following isolated tests. They use fake targets, in-memory events, local rules and a loopback server. Keychain testing remains in the separate native CI job with a temporary keychain.

```bash
cargo test --locked -p chimein-core
(cd apps/macos && source ./toolchain.sh &&
 cargo test --locked --release --bin chimein dictation::tests &&
 cargo test --locked --release --bin chimein mac::target::tests &&
 cargo test --locked --release --bin chimein mac::delivery::tests &&
 cargo test --locked --release --bin chimein mac::shortcuts::tests &&
 cargo test --locked --release --bin chimein hud::tests &&
 cargo test --locked --release --bin chimein permissions::tests &&
 cargo test --locked --release --bin chimein microphone::tests &&
 cargo test --locked --release --bin chimein llm::tests &&
 cargo test --locked --release --bin chimein llm::dictionary_tests)
```

### Microphone startup simulation

Use a disposable directory and the packaged synthetic speech from the build. Run the device-free tests before U074 and U078. The ignored comparison requires both verified local models. Record direct and captured first words separately for each model. Run two consecutive captures and repeat after 60 seconds of idle time per model. The short phrase uses the first second of speech. The quiet fixture attenuates its first 300 ms. Timing offsets in accelerated playback are audio sample offsets.

```bash
(cd apps/macos && source ./toolchain.sh &&
 export CHIMEIN_DATA_DIR="$RUN_DIR/data" CHIMEIN_TRACE_TIMING=1 &&
 export HANDY_TRANSCRIBE_WORKER_EXE="$PWD/out/ChimeIn.app/Contents/MacOS/chimein" &&
 cargo test --locked --release --bin chimein capture::tests -- --nocapture &&
 cargo test --locked --release --bin chimein delayed_begin &&
 cargo test --locked --release --bin chimein fake_device_startup -- --ignored --nocapture &&
 cargo test --locked --release --bin chimein compare_synthetic_first_words -- --ignored --nocapture)
```

The marker test starts at the fake device callback before stereo downmix and resampling. The speech comparison uses a 16 kHz mono fake device to match direct input exactly. Neither exercises physical device activation, real shortcut timing, display presentation or host insertion. Keep these logs under `artifacts/simulation/`.

The device fault test independently checks pre-frame cancellation, a two-second ring overrun and a first callback after the four-second timeout. An overrun must produce an incomplete-capture error. An expired device must close without Ready or a final. The C006 sample driver starts the 360 ms cancellation or 1600 ms stop interval on Ready. Check the first-frame deadline separately. C005 cancels before playback.
