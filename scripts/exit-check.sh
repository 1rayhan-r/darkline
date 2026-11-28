#!/bin/bash
# First-run quits: RUNS (20) runs of the app in a row for each mode, every one a first run (a
# fresh state folder, so no saved pipeline cache; on Linux an empty NVIDIA shader cache too, so
# the driver compiles cold), quitting as early as it can, which is when the GPU pipelines are
# still building or their cache is being saved:
#   headless   a bench run of one frame (READER_BENCH=1 doesn't wait for the GPU build)
#   windowed   a real window quit as soon as it can be: on macOS a quit Apple Event, as the Dock
#              sends (scripts/mac-quit.swift, retried from launch until the app takes it; a window
#              script can't reach the menu bar's Quit); on Linux the titlebar menu's Quit from a
#              window script, picked by 1 s (the menu can take a few frames to open on a busy machine)
# each with GPU pages on and off (READER_GPU=0). A run that doesn't exit 0, or doesn't quit within
# 60 s, fails (its log goes to out/exit-check/); on macOS a crash report written meanwhile fails too.
#   scripts/exit-check.sh [RUNS] [MODES]   MODES: "headless windowed" (default), APP=another build
# On Linux, windows only open inside the nested GNOME session: scripts/linux-nested/exit.sh.
set -u
cd "$(dirname "$0")/.."
RUNS=${1:-20}
MODES=${2:-headless windowed}
APP=${APP:-target/release/reader-desktop}
DOC=${DOC:-corpus/attention.pdf}
ENVP=READER  # brand::ENV_PREFIX
OS=$(uname)
if [ "$OS" = Linux ] && [[ " $MODES " == *" windowed "* ]] && [ "${READER_NESTED:-}" != 1 ]; then
  echo "windowed runs on Linux open in the nested session only (scripts/linux-nested/exit.sh); headless only" >&2
  MODES=headless
fi
OUT=out/exit-check; mkdir -p "$OUT"
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
if [ "$OS" = Darwin ]; then
  QUIT=target/mac-quit
  if [ ! -x "$QUIT" ] || [ scripts/mac-quit.swift -nt "$QUIT" ]; then
    swiftc -O scripts/mac-quit.swift -o "$QUIT" || exit 1
  fi
else
  # Linux has no Quit shortcut: the titlebar's menu, File (Right), its last item Quit (Up), Enter.
  printf '[{"t": 0.1, "type": "click", "key": "app-menu"}, {"t": 0.8, "type": "key", "name": "Right"}, {"t": 0.9, "type": "key", "name": "Up"}, {"t": 1.0, "type": "key", "name": "Enter"}]\n' > "$W/quit.json"
fi
reports() { ls ~/Library/Logs/DiagnosticReports 2>/dev/null | grep -c "^exit-check-"; }
failed=0
for mode in $MODES; do
  for gpu in 1 0; do
    bad=0
    codes=""
    before=$(reports)
    for i in $(seq "$RUNS"); do
      R="$W/run"; rm -rf "$R"; mkdir -p "$R/nv"
      BIN="$APP"
      if [ "$OS" = Darwin ]; then
        # A new name: Metal keys its shader cache by the executable.
        BIN="$R/exit-check-$$-$i"; cp "$APP" "$BIN"
      fi
      if [ "$mode" = headless ]; then
        env RUNE_DIRS_ROOT="$R/dirs" __GL_SHADER_DISK_CACHE_PATH="$R/nv" ${ENVP}_GPU=$gpu ${ENVP}_TRACE=1 ${ENVP}_BENCH=1 \
          "$BIN" --frames 1 "$DOC" > "$R/log" 2>&1 &
      elif [ "$OS" = Darwin ]; then
        env RUNE_DIRS_ROOT="$R/dirs" ${ENVP}_GPU=$gpu ${ENVP}_TRACE=1 "$BIN" "$DOC" > "$R/log" 2>&1 &
      else
        env RUNE_DIRS_ROOT="$R/dirs" __GL_SHADER_DISK_CACHE_PATH="$R/nv" ${ENVP}_GPU=$gpu ${ENVP}_TRACE=1 \
          "$BIN" --window-script "$W/quit.json" "$DOC" > "$R/log" 2>&1 &
      fi
      pid=$!
      if [ "$mode" = windowed ] && [ "$OS" = Darwin ]; then
        for _ in $(seq 200); do "$QUIT" $pid 2>/dev/null && break; kill -0 $pid 2>/dev/null || break; sleep 0.02; done
      fi
      for _ in $(seq 600); do kill -0 $pid 2>/dev/null || break; sleep 0.1; done
      if kill -0 $pid 2>/dev/null; then
        kill $pid; wait $pid 2>/dev/null
        code=hung
      else
        wait $pid; code=$?
      fi
      codes="$codes $code"
      if [ "$code" != 0 ]; then
        bad=$((bad + 1))
        cp "$R/log" "$OUT/$mode-gpu$gpu-$i.log"
      fi
    done
    new=$(( $(reports) - before ))
    if [ $bad -eq 0 ] && [ $new -eq 0 ]; then
      echo "ok    $mode, GPU $([ $gpu = 1 ] && echo on || echo off): $RUNS first-run quits, all exit 0"
    else
      echo "FAIL  $mode, GPU $([ $gpu = 1 ] && echo on || echo off): $bad of $RUNS failed, $new crash reports; exit codes:$codes"
      failed=1
    fi
  done
done
exit $failed
