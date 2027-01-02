// Sound cards the desktop window's shell opens itself, on every system.
//
// Each desktop webview limits browser capture its own way: WebKitGTK (Linux)
// gives a mono track at the page's rate, so an I/Q input arrives with Q equal
// to I (every station mirrored about the dial) and a 96 or 192 kHz card is cut
// to 48 kHz; WebView2 (Windows) and WKWebView (macOS) resample to the page's
// rate and may fold stereo to mono. The shell reads the card natively instead
// (WASAPI on Windows, Core Audio on macOS, and on Linux PipeWire, PulseAudio,
// JACK or an ALSA card directly) at the exact rate and streams interleaved f32
// frames here. The browser input is
// only a fallback, for a plain browser or when the shell lists nothing.
import { tauriInvoke } from "./rig-client"
import type { LiveIn, LiveStart, NativeDecode } from "./live.worker.ts"
import { NATIVE_PREFIX, asFloat32, type NativeInput } from "./native-inputs.ts"

export * from "./native-inputs.ts"

/** A card as the shell sends it. */
interface NativeRow {
  id: string
  label: string
  rates?: number[]
  defaultRate?: number | null
  maxChannels?: number
  isDefault?: boolean
}

/** The shell's cards, as menu entries. Empty in a plain browser. */
export async function listNativeInputs(): Promise<NativeInput[]> {
  const invoke = tauriInvoke()
  if (!invoke) return []
  try {
    const rows = (await invoke("native_inputs")) as NativeRow[]
    return rows.map((row) => ({
      deviceId: NATIVE_PREFIX + row.id,
      label: row.label,
      rates: Array.isArray(row.rates) ? row.rates.filter((rate) => rate > 0) : [],
      defaultRate: row.defaultRate ?? null,
      maxChannels: row.maxChannels ?? 0,
      isDefault: Boolean(row.isDefault),
    }))
  } catch (err) {
    // A refusal here (an ACL entry missing) would otherwise look like "no cards".
    console.warn("native_inputs failed", err)
    return []
  }
}

/** The messages to the live workers that the decoder goes by. */
const DECODER_MESSAGES: readonly LiveIn["kind"][] = ["tune", "sensitivity", "band", "blanker", "iqBalance"]

type TauriChannel = { onmessage: (message: unknown) => void }
type ChannelCtor = new () => TauriChannel

function channelCtor(): ChannelCtor | null {
  return (globalThis as { __TAURI__?: { core?: { Channel?: ChannelCtor } } }).__TAURI__?.core?.Channel ?? null
}

/** What the shell's decoder is started with. */
export type NativeDecodeStart = Required<Pick<LiveStart, "tune" | "sensitivity" | "noiseBlanker" | "band" | "iqBalance" | "swapIq">>

export interface NativeCapture {
  sampleRate: number
  channels: number
  /**
   * Decode this input in the shell, on as many threads as the computer has to
   * spare. False when the shell cannot, and the page has to decode it.
   */
  decode(settings: NativeDecodeStart, onUpdate: (update: NativeDecode) => void): Promise<boolean>
  /** Tell the shell's decoder what the live workers are told. */
  tell(message: LiveIn): void
  stop(): void
}

/**
 * Open `id` at `rate` with `channels` (2 for I/Q). `onSamples` gets interleaved
 * frames; `onFault` fires once if the card goes away; `onDropped` gets the
 * frames lost so far whenever the page fell behind and audio was thrown away.
 */
export async function startNativeCapture(
  id: string,
  rate: number,
  channels: number,
  onSamples: (frames: Float32Array) => void,
  onFault: (message: string) => void,
  onDropped?: (frames: number) => void,
): Promise<NativeCapture> {
  const invoke = tauriInvoke()
  const Channel = channelCtor()
  if (!invoke || !Channel) throw new Error("Direct sound-card input needs the desktop app.")
  let stopped = false
  let decoding = false
  const samples = new Channel()
  samples.onmessage = (message) => {
    if (stopped) return
    const frames = asFloat32(message)
    if (frames?.length) onSamples(frames)
  }
  const status = new Channel()
  status.onmessage = (message) => {
    if (stopped) return
    const event = message as { kind?: string; message?: string; frames?: number }
    if (event?.kind === "fault") onFault(event.message ?? "The input stopped.")
    else if (event?.kind === "dropped" && typeof event.frames === "number") onDropped?.(event.frames)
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
    async decode(settings, onUpdate) {
      const updates = new Channel()
      updates.onmessage = (message) => {
        if (!stopped) onUpdate(message as NativeDecode)
      }
      try {
        await invoke("native_decode_start", { token: started.token, settings, onUpdate: updates })
        decoding = !stopped
        return true
      } catch (err) {
        console.warn("native_decode_start failed", err)
        return false
      }
    },
    tell(message) {
      if (!decoding || stopped || !DECODER_MESSAGES.includes(message.kind)) return
      void invoke("native_decode_change", { token: started.token, change: message }).catch((err: unknown) => console.warn("native_decode_change failed", err))
    },
    stop() {
      if (stopped) return
      stopped = true
      void invoke("native_capture_stop", { token: started.token }).catch(() => {})
    },
  }
}
