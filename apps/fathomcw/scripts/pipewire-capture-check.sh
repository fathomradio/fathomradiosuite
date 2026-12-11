#!/usr/bin/env bash
# Check the desktop shell's PipeWire capture against a private PipeWire.
#
# Starts PipeWire and WirePlumber in a scratch runtime directory, makes a
# virtual cable (a sink that comes back out as a source), plays a 700 Hz I/Q
# tone (sine left, cosine right) into it, and runs the ignored test that opens
# the cable through the shell and checks the frames: both channels loud,
# independent, and at 700 Hz.
#
# Needs: pipewire, wireplumber, pipewire-bin (pw-loopback, pw-play), python3
# with numpy, and the src-tauri build dependencies (libpipewire-0.3-dev,
# libclang-dev among them).
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d)
export XDG_RUNTIME_DIR="$work/run"
mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
pids=()
cleanup() { kill "${pids[@]}" 2>/dev/null || true; rm -rf "$work"; }
trap cleanup EXIT

python3 - "$work/tone.wav" <<'PY'
import sys, wave
import numpy as np
rate = 48000
t = np.arange(rate * 30) / rate
frames = np.stack([0.5 * np.sin(2 * np.pi * 700 * t), 0.5 * np.cos(2 * np.pi * 700 * t)], 1)
with wave.open(sys.argv[1], "wb") as out:
    out.setnchannels(2)
    out.setsampwidth(2)
    out.setframerate(rate)
    out.writeframes((frames * 32767).astype("<i2").tobytes())
PY

pipewire >"$work/pipewire.log" 2>&1 & pids+=($!)
sleep 1
wireplumber >"$work/wireplumber.log" 2>&1 & pids+=($!)
sleep 2
pw-loopback \
  --capture-props='media.class=Audio/Sink node.name=fathom_test_in node.description=FathomTestIn audio.channels=2' \
  --playback-props='media.class=Audio/Source node.name=fathom_test_cable node.description=FathomTestCable audio.channels=2' \
  >"$work/loopback.log" 2>&1 & pids+=($!)
sleep 1
pw-play --target fathom_test_in "$work/tone.wav" >"$work/play.log" 2>&1 & pids+=($!)
sleep 1

mkdir -p web/dist
[ -f web/dist/index.html ] || echo '<!doctype html><title>Fathom</title>' > web/dist/index.html
cd src-tauri
FATHOM_PW_SOURCE=FathomTestCable cargo test --bin fathom-desktop pipewire_source -- --ignored --nocapture
