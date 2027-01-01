// HamDRM digital pictures: the signal, the file that is coming in, and how one is sent.

import type { Heard } from "./api.ts"
import type { Shot } from "./shots.ts"

export type DigitalSignal = Extract<Heard, { type: "digital_signal" }>
export type DigitalFile = Extract<Heard, { type: "digital_file" }>

/** The signal now, and the newest file. */
export interface Digital {
  signal: DigitalSignal | null
  file: DigitalFile | null
}
export const NO_DIGITAL: Digital = { signal: null, file: null }

export function takeDigital(old: Digital, heard: Heard): Digital {
  switch (heard.type) {
    case "digital_signal":
      return { ...old, signal: heard }
    case "digital_file":
      return { ...old, file: heard }
    case "digital_lost":
    case "started":
    case "away":
    case "ended":
      return old.signal ? { ...old, signal: null } : old
    default:
      return old
  }
}

/** `N0CALL · mode B, 16 points, 2.3 kHz · 24 dB · 40 Hz high` */
export function signalText(s: DigitalSignal): string {
  const off = Math.round(Math.abs(s.off_hz))
  return [s.call || "Callsign not received yet", `mode ${s.robustness}, ${s.points} points, ${s.wide ? "2.5" : "2.3"} kHz`, `${Math.round(s.snr_db)} dB`, ...(off >= 5 ? [`${off} Hz ${s.off_hz > 0 ? "high" : "low"}`] : []), ...(s.audio ? ["speech or text, which is not decoded"] : s.good ? [] : ["too weak for the data"])].join(" · ")
}

/** `cq.jpg: 12 of 40 parts` */
export function fileText(f: DigitalFile): string {
  const count = f.of === null ? `${f.parts} part${f.parts === 1 ? "" : "s"}` : `${f.parts} of ${f.of} parts`
  const name = f.name === "file.bin" && !f.whole ? "File without a name yet" : f.name
  return `${name}: ${f.whole ? "complete" : f.over ? `incomplete, ${count}` : count}`
}

/** Name and size. The time comes from the file. */
export const DIGITAL_FORMATS: Record<string, readonly [name: string, width: number, height: number, seconds: number]> = {
  "hamdrm-320": ["HamDRM", 320, 240, 0],
  "hamdrm-640": ["HamDRM", 640, 480, 0],
  "hamdrm-800": ["HamDRM", 800, 600, 0],
}

export type Parcel = { robustness: "a" | "b" | "e"; points: 4 | 16 | 64; spare: number; call: string; name: string }

export const ROBUSTNESS = [["e", "E, for poor conditions"], ["b", "B, usual"], ["a", "A, fastest"]] as const
export const POINTS = [[4, "4 points, for weak signals"], [16, "16 points, usual"], [64, "64 points, for strong signals"]] as const
/** How much of the file can be lost, in percent. */
export const SPARE = ["None", "12%", "25%", "37%", "50%"]

/** `N0CALL-20270101T1530.jpg` */
export const parcelName = (call: string, ms: number) => `${call.toUpperCase().replace(/[^A-Z0-9]+/g, "-")}-${new Date(ms).toISOString().slice(0, 16).replace(/[-:]/g, "")}.jpg`

const LARGEST = 1600

/** A whole picture as one of those received. Larger ones are made smaller. */
export async function shotOf(f: DigitalFile & { image: string }, call: string, dialHz: number | null, test: boolean): Promise<Omit<Shot, "key">> {
  const raw = atob(f.image)
  const image = await createImageBitmap(new Blob([Uint8Array.from(raw, (c) => c.charCodeAt(0))]))
  const by = Math.min(1, LARGEST / Math.max(image.width, image.height))
  const canvas = document.createElement("canvas")
  const width = (canvas.width = Math.max(1, Math.round(image.width * by)))
  const height = (canvas.height = Math.max(1, Math.round(image.height * by)))
  const g = canvas.getContext("2d")!
  g.fillRect(0, 0, width, height)
  g.drawImage(image, 0, 0, width, height)
  return { picture: null, name: call ? `HamDRM from ${call}` : "HamDRM", width, height, rgba: g.getImageData(0, 0, width, height).data, rows: height, header: true, offHz: 0, atMs: f.at_ms, dialHz, test, call }
}
