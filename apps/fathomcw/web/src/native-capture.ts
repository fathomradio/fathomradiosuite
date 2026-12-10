// Sound cards the Linux desktop window opens itself.
//
// WebKitGTK gives getUserMedia a mono track at the page's rate: an I/Q input
// arrives with Q equal to I (every station mirrored about the dial) and a
// 96 or 192 kHz card is cut to 48 kHz. The shell reads these cards through
// ALSA at the exact rate and streams interleaved f32 frames here instead.
import { tauriInvoke } from "./rig-client"
import type { AudioInput } from "./audio-inputs"

/** Input ids that belong to the shell, not to getUserMedia. */
export const NATIVE_PREFIX = "native:"
export const NATIVE_RATE_KEY = "fathom.nativeRate"
export const NATIVE_RATES = [48000, 96000, 192000] as const

export function isNativeInput(id: string): boolean {
  return id.startsWith(NATIVE_PREFIX)
}

export function savedNativeRate(): number {
  const saved = Number(localStorage.getItem(NATIVE_RATE_KEY))
  return (NATIVE_RATES as readonly number[]).includes(saved) ? saved : 48000
}

/** The shell's cards, as menu entries. Empty in a browser or off Linux. */
export async function listNativeInputs(): Promise<AudioInput[]> {
  const invoke = tauriInvoke()
  if (!invoke) return []
  try {
    const rows = (await invoke("native_inputs")) as { id: string; label: string }[]
    return rows.map((row) => ({ deviceId: NATIVE_PREFIX + row.id, label: row.label }))
  } catch (err) {
    // A refusal here (an ACL entry missing) would otherwise look like "no cards".
    console.warn("native_inputs failed", err)
    return []
  }
}

type TauriChannel = { onmessage: (message: unknown) => void }
type ChannelCtor = new () => TauriChannel

function channelCtor(): ChannelCtor | null {
  return (globalThis as { __TAURI__?: { core?: { Channel?: ChannelCtor } } }).__TAURI__?.core?.Channel ?? null
}

/** Raw channel payloads arrive as an ArrayBuffer; tolerate a typed-array view too. */
export function asFloat32(message: unknown): Float32Array | null {
  if (message instanceof ArrayBuffer) return new Float32Array(message)
  if (ArrayBuffer.isView(message)) {
    const view = message as ArrayBufferView
    if (view.byteLength % 4 !== 0) return null
    return new Float32Array(view.buffer.slice(view.byteOffset, view.byteOffset + view.byteLength))
  }
  return null
}

export interface NativeCapture {
  sampleRate: number
  channels: number
  stop(): void
}

/**
 * Open `id` at `rate` with `channels` (2 for I/Q). `onSamples` gets interleaved
 * frames; `onFault` fires once if the card goes away.
 */
export async function startNativeCapture(
  id: string,
  rate: number,
  channels: number,
  onSamples: (frames: Float32Array) => void,
  onFault: (message: string) => void,
): Promise<NativeCapture> {
  const invoke = tauriInvoke()
  const Channel = channelCtor()
  if (!invoke || !Channel) throw new Error("Direct sound-card input needs the desktop app.")
  let stopped = false
  const samples = new Channel()
  samples.onmessage = (message) => {
    if (stopped) return
    const frames = asFloat32(message)
    if (frames?.length) onSamples(frames)
  }
  const status = new Channel()
  status.onmessage = (message) => {
    if (stopped) return
    const event = message as { kind?: string; message?: string }
    if (event?.kind === "fault") onFault(event.message ?? "The input stopped.")
  }
  const started = (await invoke("native_capture_start", {
    device: id.slice(NATIVE_PREFIX.length),
    rate,
    channels,
    onSamples: samples,
    onStatus: status,
  })) as { token: number; sampleRate: number; channels: number }
  return {
    sampleRate: started.sampleRate,
    channels: started.channels,
    stop() {
      if (stopped) return
      stopped = true
      void invoke("native_capture_stop", { token: started.token }).catch(() => {})
    },
  }
}
