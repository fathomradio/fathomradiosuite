/** Dial, pitch, sideband, dial reference, copy count, noise blanker, and I/Q balance. The chosen input is stored separately. */
export const SETTINGS_KEY = "fathom.settings"

export interface UiSettings {
  dialKhz: number
  pitchHz: number
  sideband: string
  dialReference: string
  copies: number
  noiseBlanker: NoiseBlanker
  /** Correct gain and phase mismatch between I and Q. Only I/Q input uses it. */
  iqBalance: boolean
  /** Added to the radio's dial (transverter LO), kHz. */
  transverterKhz: number
  /** Reference calibration, parts per million. */
  ppm: number
  /** Use the CW pitch the radio reports over CAT, when it reports one. */
  pitchFromRadio: boolean
}

/** Impulse blanker on the incoming audio. Off unless the operator turns it on. */
export type NoiseBlanker = "off" | "low" | "medium" | "high"
export const NOISE_BLANKERS: NoiseBlanker[] = ["off", "low", "medium", "high"]

export const DEFAULT_SETTINGS: UiSettings = {
  dialKhz: 7000,
  pitchHz: 600,
  sideband: "cw",
  dialReference: "auto",
  copies: 2,
  noiseBlanker: "off",
  iqBalance: false,
  transverterKhz: 0,
  ppm: 0,
  pitchFromRadio: true,
}

const SIDEBANDS = new Set(["auto", "cw", "cw-r", "usb", "lsb"])
const DIALS = new Set(["auto", "carrier", "suppressed"])

function finiteNumber(value: unknown, fallback: number): number {
  return typeof value === "number" && Number.isFinite(value) ? value : fallback
}

/** Read a saved settings blob. Anything unreadable or out of range falls back to the defaults. */
export function readSettings(raw: string | null): UiSettings {
  if (!raw) return { ...DEFAULT_SETTINGS }
  try {
    const parsed = JSON.parse(raw) as Partial<UiSettings>
    const copies = finiteNumber(parsed.copies, DEFAULT_SETTINGS.copies)
    return {
      dialKhz: finiteNumber(parsed.dialKhz, DEFAULT_SETTINGS.dialKhz),
      pitchHz: finiteNumber(parsed.pitchHz, DEFAULT_SETTINGS.pitchHz),
      sideband: SIDEBANDS.has(parsed.sideband ?? "") ? (parsed.sideband as string) : DEFAULT_SETTINGS.sideband,
      dialReference: DIALS.has(parsed.dialReference ?? "") ? (parsed.dialReference as string) : DEFAULT_SETTINGS.dialReference,
      copies: Number.isInteger(copies) && copies >= 1 ? copies : DEFAULT_SETTINGS.copies,
      noiseBlanker: NOISE_BLANKERS.includes(parsed.noiseBlanker as NoiseBlanker)
        ? (parsed.noiseBlanker as NoiseBlanker)
        : DEFAULT_SETTINGS.noiseBlanker,
      iqBalance: parsed.iqBalance === true,
      transverterKhz: finiteNumber(parsed.transverterKhz, 0),
      ppm: Math.max(-200, Math.min(200, finiteNumber(parsed.ppm, 0))),
      pitchFromRadio: typeof parsed.pitchFromRadio === "boolean" ? parsed.pitchFromRadio : DEFAULT_SETTINGS.pitchFromRadio,
    }
  } catch {
    return { ...DEFAULT_SETTINGS }
  }
}

export function writeSettings(settings: UiSettings): string {
  return JSON.stringify({
    dialKhz: settings.dialKhz,
    pitchHz: settings.pitchHz,
    sideband: settings.sideband,
    dialReference: settings.dialReference,
    copies: settings.copies,
    noiseBlanker: settings.noiseBlanker,
    iqBalance: settings.iqBalance,
    transverterKhz: settings.transverterKhz,
    ppm: settings.ppm,
    pitchFromRadio: settings.pitchFromRadio,
  })
}
