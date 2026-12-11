// What the desktop shell says about its own cards, and the choices made from
// that. No runtime imports, so node tests can load it.
import type { AudioInput } from "./audio-inputs.ts"

/** Input ids that belong to the shell, not to getUserMedia. */
export const NATIVE_PREFIX = "native:"
export const NATIVE_RATE_KEY = "fathom.nativeRate"
export const NATIVE_RATES = [48000, 96000, 192000] as const

export function isNativeInput(id: string): boolean {
  return id.startsWith(NATIVE_PREFIX)
}

/** The rate last picked. Any positive rate: whether the card has it is checked at start. */
export function savedNativeRate(): number {
  const saved = Number(localStorage.getItem(NATIVE_RATE_KEY))
  return Number.isFinite(saved) && saved > 0 ? saved : 48000
}

/** One of the shell's cards, as a menu entry, with what the card can do. */
export interface NativeInput extends AudioInput {
  /** Rates the card runs at. Empty when the shell cannot tell before opening it (ALSA). */
  rates: number[]
  /** The rate the system runs the card at now, when known. */
  defaultRate: number | null
  /** Most channels the card gives; 0 when unknown. */
  maxChannels: number
  /** The system's default input, which follows the operating system's choice. */
  isDefault: boolean
}

/** The input to use when nothing usable is saved: the system default, else the first card. */
export function defaultNativeInput(inputs: readonly NativeInput[]): string {
  return (inputs.find((input) => input.isDefault) ?? inputs[0])?.deviceId ?? ""
}

/** Rates the menu offers for this card: its own, or the usual SDR rates when it cannot say. */
export function nativeRatesFor(input: NativeInput | undefined): number[] {
  return input?.rates.length ? input.rates : [...NATIVE_RATES]
}

/** The rate to open this card at: the one asked for if the card has it, else the card's own. */
export function nativeRateFor(input: NativeInput | undefined, wanted: number): number {
  const rates = nativeRatesFor(input)
  if (rates.includes(wanted)) return wanted
  if (input?.defaultRate && rates.includes(input.defaultRate)) return input.defaultRate
  return rates.includes(48000) ? 48000 : rates[0]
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
