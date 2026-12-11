#!/usr/bin/env bash
# Check the desktop shell's capture through a real Linux sound server.
#
#   scripts/sound-server-capture-check.sh pipewire|pulseaudio|jack
#
# Starts a private server in a scratch runtime directory, plays a 700 Hz tone
# into it, and runs the ignored test that opens the source through the shell
# and checks the frames.
#
# - pipewire: PipeWire + WirePlumber, a virtual cable (a sink that comes back
#   out as a source), an I/Q tone (sine left, cosine right); checks both
#   channels are loud, independent, and at 700 Hz. With FATHOM_TEST_UNPLUG=1
#   the cable is removed a second after the capture opens, and the capture
#   must report that it stopped. FATHOM_TEST_UNPLUG=freeze stalls the cable
#   instead, so no error comes from the server and the watchdog must notice.
# - pulseaudio: a PulseAudio server with a null sink, the same I/Q tone,
#   captured from the sink's monitor source. With FATHOM_TEST_UNPLUG=1 the
#   sink is removed a second after the capture opens.
# - jack: a JACK server on its dummy driver, a 700 Hz metronome tone patched
#   to Fathom's input port once it opens; checks one channel.
#
# Run it under `dbus-run-session --` where no session bus is running.
# Needs the server packages (pipewire wireplumber pipewire-bin, pulseaudio
# pulseaudio-utils, or jackd2), python3 with numpy, and the src-tauri build
# dependencies (libpipewire-0.3-dev, libjack-jackd2-dev, libclang-dev among them).
set -euo pipefail
server=${1:?usage: $0 pipewire|pulseaudio|jack}
cd "$(dirname "$0")/.."
work=$(mktemp -d)
export XDG_RUNTIME_DIR="$work/run"
mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
pids=()
cleanup() { kill "${pids[@]}" 2>/dev/null || true; kill -CONT "${pids[@]}" 2>/dev/null || true; rm -rf "$work" /tmp/fathom-capture-open; }
trap cleanup EXIT
rm -f /tmp/fathom-capture-open

tone() {
  python3 - "$1" <<'PY'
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
}

case "$server" in
  pipewire)
    tone "$work/tone.wav"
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
    loopback=${pids[2]}
    export FATHOM_TEST_SOURCE=FathomTestCable FATHOM_TEST_SERVER=PipeWire FATHOM_TEST_CHANNELS=2
    if [ -n "${FATHOM_TEST_UNPLUG:-}" ]; then
      # Pull the cable out a second after the capture opens: PipeWire says
      # nothing, so the capture's own watchdog has to notice.
      (
        while [ ! -e /tmp/fathom-capture-open ]; do sleep 0.1; done
        sleep 1
        if [ "$FATHOM_TEST_UNPLUG" = freeze ]; then kill -STOP "$loopback"; else kill "$loopback"; fi
      ) & pids+=($!)
    fi
    ;;
  pulseaudio)
    tone "$work/tone.wav"
    pulseaudio --daemonize=no --exit-idle-time=-1 -n \
      -L module-native-protocol-unix \
      -L "module-null-sink sink_name=fathom_test sink_properties=device.description=FathomTest rate=48000 channels=2" \
      >"$work/pulse.log" 2>&1 & pids+=($!)
    sleep 2
    paplay --device=fathom_test "$work/tone.wav" >"$work/play.log" 2>&1 & pids+=($!)
    export FATHOM_TEST_SOURCE="Monitor of FathomTest" FATHOM_TEST_SERVER=PulseAudio FATHOM_TEST_CHANNELS=2
    if [ -n "${FATHOM_TEST_UNPLUG:-}" ]; then
      # Remove the sink (and its monitor) a second after the capture opens.
      (
        while [ ! -e /tmp/fathom-capture-open ]; do sleep 0.1; done
        sleep 1
        pactl unload-module module-null-sink
      ) & pids+=($!)
    fi
    ;;
  jack)
    jackd --no-realtime -d dummy -r 48000 -p 1024 >"$work/jack.log" 2>&1 & pids+=($!)
    sleep 2
    jack_metro -n fathom_tone -b 60 -f 700 -A 0.5 -D 995 >"$work/metro.log" 2>&1 & pids+=($!)
    # Patch the tone to Fathom's input port as soon as the test opens it.
    (
      while [ ! -e /tmp/fathom-capture-open ]; do sleep 0.1; done
      for port in $(jack_lsp | grep -E '^cpal_client.*:in' || true); do
        jack_disconnect system:capture_1 "$port" 2>/dev/null || true
        jack_disconnect system:capture_2 "$port" 2>/dev/null || true
        jack_connect fathom_tone:60_bpm "$port"
      done
    ) & pids+=($!)
    export FATHOM_TEST_SOURCE="Fathom's input ports" FATHOM_TEST_SERVER=JACK FATHOM_TEST_CHANNELS=1
    ;;
  *)
    echo "unknown server: $server" >&2
    exit 2
    ;;
esac
sleep 1

mkdir -p web/dist
[ -f web/dist/index.html ] || echo '<!doctype html><title>Fathom</title>' > web/dist/index.html
cd src-tauri
cargo test --bin fathom-desktop sound_server_source -- --ignored --nocapture
