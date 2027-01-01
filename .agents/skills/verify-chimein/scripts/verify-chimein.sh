#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../../../.." && pwd)"
APP_BIN="$REPO_ROOT/apps/macos/out/ChimeIn.app/Contents/MacOS/chimein"
INLINE_BIN="$REPO_ROOT/apps/macos/out/ChimeIn.app/Contents/Resources/ChimeIn Inline.app/Contents/MacOS/ChimeInInline"
CUA_BIN="${CUA_DRIVER_BIN:-/Applications/CuaDriver.app/Contents/MacOS/cua-driver}"

usage() {
  cat <<'EOF' >&2
Usage:
  verify-chimein.sh launch <run_dir> [--window-only]
  verify-chimein.sh doctor <run_dir> [--window-only]
  verify-chimein.sh capture <run_dir> <window_id> <out.png>
  verify-chimein.sh hud-capture <run_dir> <out.png> [timeout_s]
  verify-chimein.sh cli <run_dir> <chimein-args...>
  verify-chimein.sh verify-inline <run_dir>
  verify-chimein.sh cleanup <run_dir>
EOF
  exit 2
}

ensure_cua_daemon() {
  if "$CUA_BIN" status >/dev/null 2>&1; then
    return 0
  fi
  nohup "$CUA_BIN" serve --no-permissions-gate --no-overlay >/tmp/cua-driver-verify.log 2>&1 </dev/null &
  for _ in $(seq 1 30); do
    if "$CUA_BIN" status >/dev/null 2>&1; then
      return 0
    fi
    sleep 0.25
  done
  echo "ERROR: cua-driver daemon failed to become ready (see /tmp/cua-driver-verify.log)" >&2
  return 1
}

find_main_window_id() {
  local pid="$1"
  local session="$2"
  "$CUA_BIN" call list_windows "{\"pid\":$pid,\"session\":\"$session\"}" 2>/dev/null | python3 -c '
import json, sys
try:
    d = json.load(sys.stdin)
except Exception:
    sys.exit(0)
ws = d.get("windows") or d.get("result", {}).get("windows", [])
for w in ws:
    if w.get("title") == "ChimeIn" and w.get("layer", 0) == 0:
        print(w["window_id"])
        break
'
}

cmd_launch() {
  local run_dir="$1"
  if [[ ! -x "$APP_BIN" ]]; then
    echo "ERROR: Missing $APP_BIN. Build first with: (cd apps/macos && ./package.sh)" >&2
    exit 1
  fi
  mkdir -p "$run_dir/data" "$run_dir/artifacts"
  ensure_cua_daemon

  local session="chimein-v-$(basename "$run_dir" | tr -cd 'a-zA-Z0-9_-' | tail -c 24)"
  printf '%s\n' "$session" >"$run_dir/session.txt"
  : >"$run_dir/chimein.log"

  local lang="${CHIMEIN_LANG:-en}"
  CHIMEIN_DATA_DIR="$run_dir/data" CHIMEIN_LANG="$lang" \
    "$APP_BIN" --background >"$run_dir/chimein.log" 2>&1 </dev/null &
  local pid=$!
  printf '%s\n' "$pid" >"$run_dir/chimein.pid"

  local ready=0
  local wid=""
  for _ in $(seq 1 60); do
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "ERROR: ChimeIn process $pid exited prematurely:" >&2
      cat "$run_dir/chimein.log" >&2
      exit 1
    fi
    if [[ "${2:-}" == --window-only ]] || grep -q "chimein: loaded model=" "$run_dir/chimein.log" 2>/dev/null; then
      wid="$(find_main_window_id "$pid" "$session")"
      if [[ -n "$wid" ]]; then
        ready=1
        break
      fi
    fi
    sleep 0.25
  done

  if [[ "$ready" -ne 1 ]]; then
    echo "ERROR: Timed out waiting for ChimeIn model load + AX window (pid=$pid)" >&2
    cat "$run_dir/chimein.log" >&2
    exit 1
  fi

  echo "LAUNCHED pid=$pid window_id=$wid session=$session data_dir=$run_dir/data"
}

cmd_doctor() {
  local run_dir="$1"
  local pid_file="$run_dir/chimein.pid"
  local sess_file="$run_dir/session.txt"
  local log_file="$run_dir/chimein.log"

  [[ -f "$pid_file" ]] || { echo "DOCTOR FAIL: missing $pid_file" >&2; exit 1; }
  local pid
  pid="$(cat "$pid_file")"
  local session
  session="$(cat "$sess_file")"

  if ! "$CUA_BIN" status >/dev/null 2>&1; then
    echo "DOCTOR FAIL: cua-driver daemon is not running" >&2
    exit 1
  fi
  if ! kill -0 "$pid" 2>/dev/null; then
    echo "DOCTOR FAIL: owned ChimeIn PID $pid is not alive" >&2
    exit 1
  fi
  local proc_path
  proc_path="$(ps -p "$pid" -o comm= 2>/dev/null || true)"
  if [[ "$proc_path" != *"ChimeIn.app/Contents/MacOS/chimein"* ]]; then
    echo "DOCTOR FAIL: PID $pid is not ChimeIn.app ($proc_path)" >&2
    exit 1
  fi
  if [[ "${2:-}" != --window-only ]] && ! grep -q "chimein: loaded model=" "$log_file" 2>/dev/null; then
    echo "DOCTOR FAIL: model not loaded in $log_file" >&2
    exit 1
  fi
  if grep -qiE "panicked at|fatal error" "$log_file" 2>/dev/null; then
    echo "DOCTOR FAIL: panic/fatal error detected in $log_file" >&2
    exit 1
  fi

  local wid
  wid="$(find_main_window_id "$pid" "$session")"
  if [[ -z "$wid" ]]; then
    echo "DOCTOR FAIL: no ChimeIn main window found for PID $pid" >&2
    exit 1
  fi

  local elem_count
  elem_count="$("$CUA_BIN" call get_window_state "{\"pid\":$pid,\"window_id\":$wid,\"session\":\"$session\",\"include_screenshot\":false,\"max_elements\":40}" \
    | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d.get("returned_element_count", d.get("result",{}).get("returned_element_count", 0)))')"
  if [[ "${elem_count:-0}" -lt 5 ]]; then
    echo "DOCTOR FAIL: AX tree returned too few elements ($elem_count) for window $wid" >&2
    exit 1
  fi

  if [[ "${2:-}" == --window-only ]]; then
    echo "WINDOW ONLY (engine readiness unchecked)"
  else
    echo "DOCTOR OK"
  fi
  echo "PID=$pid"
  echo "WINDOW_ID=$wid"
  echo "SESSION=$session"
  echo "DATA_DIR=$run_dir/data"
  echo "ELEMENTS=$elem_count"
}

cmd_capture() {
  local run_dir="$1"
  local wid="$2"
  local out="$3"
  mkdir -p "$(dirname "$out")"
  /usr/sbin/screencapture -x -l "$wid" "$out"
  [[ -s "$out" ]] || { echo "ERROR: screenshot empty at $out" >&2; exit 1; }
  echo "CAPTURED $out (window_id=$wid)"
}

cmd_hud_capture() {
  local run_dir="$1"
  local out="$2"
  local timeout_s="${3:-6}"
  local pid
  pid="$(cat "$run_dir/chimein.pid")"
  mkdir -p "$(dirname "$out")"

  local session
  session="$(cat "$run_dir/session.txt")"
  python3 - "$CUA_BIN" "$pid" "$out" "$session" "$timeout_s" <<'PYHUD'
import json, os, subprocess, sys, time
driver, pid, out, session, timeout = sys.argv[1:]
args = json.dumps({"pid": int(pid), "session": session})
deadline = time.monotonic() + float(timeout)
while time.monotonic() < deadline:
    data = json.loads(subprocess.check_output([driver, "call", "list_windows", args]))
    for w in data.get("result", data).get("windows", []):
        if (w["pid"] == int(pid) and w.get("title") == "ChimeIn HUD"
                and w.get("layer", 0) > 0 and w.get("is_on_screen")):
            wid = w["window_id"]
            subprocess.run(["/usr/sbin/screencapture", "-x", "-l", str(wid), out], check=True)
            if os.path.getsize(out):
                print(f"HUD_CAPTURED {out} window_id={wid} layer={w['layer']} bounds={w['bounds']}")
                sys.exit(0)
    time.sleep(0.12)
sys.exit(f"ERROR: ChimeIn HUD overlay not found within {timeout}s for pid={pid}")
PYHUD
}

cmd_cli() {
  local run_dir="$1"
  shift
  mkdir -p "$run_dir/data"
  CHIMEIN_DATA_DIR="$run_dir/data" "$APP_BIN" "$@"
}

cmd_verify_inline() {
  local run_dir="$1"
  [[ -n "$run_dir" ]] || { echo "ERROR: verify-inline requires <run_dir>" >&2; exit 1; }
  [[ -x "$INLINE_BIN" ]] || { echo "ERROR: Missing $INLINE_BIN" >&2; exit 1; }
  mkdir -p "$run_dir/data"
  CHIMEIN_DATA_DIR="$run_dir/data" "$INLINE_BIN" --verify-server
}

cmd_cleanup() {
  local run_dir="$1"
  if [[ -f "$run_dir/session.txt" ]]; then
    local session
    session="$(cat "$run_dir/session.txt")"
    "$CUA_BIN" call end_session "{\"session\":\"$session\"}" >/dev/null 2>&1 || true
    rm -f "$run_dir/session.txt"
  fi
  if [[ -f "$run_dir/chimein.pid" ]]; then
    local pid
    pid="$(cat "$run_dir/chimein.pid")"
    if kill -0 "$pid" 2>/dev/null; then
      kill -TERM "$pid" 2>/dev/null || true
      for _ in $(seq 1 12); do
        kill -0 "$pid" 2>/dev/null || break
        sleep 0.25
      done
      if kill -0 "$pid" 2>/dev/null; then
        kill -KILL "$pid" 2>/dev/null || true
      fi
    fi
    rm -f "$run_dir/chimein.pid"
  fi
  rm -rf "$run_dir/data"
  echo "CLEANUP OK (artifacts preserved at $run_dir/artifacts)"
}

[[ $# -ge 2 ]] || usage
sub="$1"
shift
if [[ "$sub" == launch || "$sub" == doctor ]]; then
  [[ $# == 1 || ( $# == 2 && "$2" == --window-only ) ]] || usage
fi
case "$sub" in
  launch)        cmd_launch "$@" ;;
  doctor)        cmd_doctor "$@" ;;
  capture)       [[ $# -eq 3 ]] || usage; cmd_capture "$@" ;;
  hud-capture)   [[ $# -ge 2 ]] || usage; cmd_hud_capture "$@" ;;
  cli)           [[ $# -ge 2 ]] || usage; cmd_cli "$@" ;;
  verify-inline) cmd_verify_inline "$@" ;;
  cleanup)       cmd_cleanup "$@" ;;
  *)             usage ;;
esac
