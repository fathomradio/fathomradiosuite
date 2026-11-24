/** Dial, pitch, sideband, dial reference, and copy count. The chosen input is stored separately. */
export const SETTINGS_KEY = "fathom.settings"

export interface UiSettings {
  dialKhz: number
  pitchHz: number
  sideband: string
  dialReference: string
  copies: number
}

export const DEFAULT_SETTINGS: UiSettings = {
  dialKhz: 7000,
  pitchHz: 600,
  sideband: "cw",
  dialReference: "auto",
  copies: 2,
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
  })
}
