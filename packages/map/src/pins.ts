/**
 * Colours for pins by band, by kind of mode or by overlay. Plain data that an
 * app can store. Pure functions with no DOM.
 */

import type { MapObservation } from "./stations.ts"
import { overlay } from "./overlays.ts"

/** Amateur bands: name, edges in kHz over all regions, and the usual colour. */
export const BANDS = [
  ["2200m", 135, 138, "#7a5195"],
  ["630m", 472, 479, "#955196"],
  ["160m", 1_800, 2_000, "#b0508f"],
  ["80m", 3_500, 4_000, "#c94f7c"],
  ["60m", 5_250, 5_450, "#dd5564"],
  ["40m", 7_000, 7_300, "#ea6a45"],
  ["30m", 10_100, 10_150, "#ee8424"],
  ["20m", 14_000, 14_350, "#e0a100"],
  ["17m", 18_068, 18_168, "#bdb000"],
  ["15m", 21_000, 21_450, "#8fb91f"],
  ["12m", 24_890, 24_990, "#4fbd4f"],
  ["10m", 28_000, 29_700, "#00bb80"],
  ["6m", 50_000, 54_000, "#00b3a6"],
  ["4m", 69_900, 70_500, "#00a7c4"],
  ["2m", 144_000, 148_000, "#1f97d8"],
  ["1.25m", 220_000, 225_000, "#4f86e0"],
  ["70cm", 420_000, 450_000, "#7575e0"],
  ["33cm", 902_000, 928_000, "#9367d6"],
  ["23cm", 1_240_000, 1_300_000, "#ab5fc6"],
] as const
export type BandName = (typeof BANDS)[number][0]

/** The band that holds a frequency in hertz. */
export function bandOf(hz: number | undefined): BandName | undefined {
  if (hz === undefined) return undefined
  return BANDS.find(([, from, to]) => hz >= from * 1000 && hz <= to * 1000)?.[0]
}

export const MODE_LABELS = { cw: "CW", phone: "Phone", digital: "Digital" } as const
export type ModeKind = keyof typeof MODE_LABELS

/** The kind of a mode such as `CW`, `USB` or `FT8`. An empty one is unknown. */
export function modeKind(mode: string | undefined): ModeKind | undefined {
  const m = mode?.trim().toUpperCase()
  if (!m) return undefined
  if (/^CW/.test(m)) return "cw"
  if (/^(SSB|USB|LSB|AM|FM|NFM|WFM|DV|DIGITALVOICE|DSTAR|C4FM|DMR|FREEDV|PHONE)$/.test(m)) return "phone"
  return "digital"
}

export type PinColoring = "layer" | "band" | "mode"

export interface PinDisplay {
  color: PinColoring
  /** Draw the square that holds a reported point, at the size of the grid cells. */
  squares: boolean
  bands: Record<BandName, string>
  modes: Record<ModeKind, string>
  /** Colours of overlays that are not the usual ones. */
  layers: Record<string, string>
}

export const DEFAULT_PINS: PinDisplay = {
  color: "layer",
  squares: false,
  bands: Object.fromEntries(BANDS.map(([name, , , color]) => [name, color])) as Record<BandName, string>,
  modes: { cw: "#e0a100", phone: "#4f86e0", digital: "#00bb80" },
  layers: {},
}

/** The colour of a pin whose band or mode is not known. */
const UNKNOWN = "var(--color-muted)"

/** An app's own style comes first, then the operator's choice. */
export function pinColor(observation: MapObservation, pins: PinDisplay = DEFAULT_PINS): string {
  if (observation.style?.color) return observation.style.color
  if (pins.color === "band") {
    const band = bandOf(observation.frequencyHz) ?? observation.band?.trim().toLowerCase()
    return pins.bands[band as BandName] ?? UNKNOWN
  }
  if (pins.color === "mode") {
    const kind = modeKind(observation.mode)
    return kind ? pins.modes[kind] : UNKNOWN
  }
  return pins.layers[observation.layer] ?? overlay(observation.layer)?.color ?? "currentColor"
}
