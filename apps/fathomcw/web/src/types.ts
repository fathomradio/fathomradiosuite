import type { ColumnRing } from "./column-ring"

export type TimedChar = {
  ch: string
  timeSec: number
}

export type Channel = {
  id: number
  frequencyHz: number
  wpm: number
  snrDb: number
  text: string
  chars?: TimedChar[]
  callsigns: string[]
}

export type Spot = {
  callsign: string
  frequencyKhz: number
  rfHz?: number
  frequencyHz: number
  wpm: number
  snrDb: number
  timeUtc: string
  text: string
  confirmed?: boolean
  copies?: number
  copiesNeeded?: number
  inMaster?: boolean
}

export type Spectrogram = {
  sampleRate: number
  hop: number
  bins: number
  binHz: number
  freqMinHz: number
  columns: number[] | Uint8Array
  columnCount: number
  /** dBFS of byte 0 and byte 255. */
  dbMin?: number
  dbMax?: number
  /** Live history. When set, the painter reads rows here and `columns` is empty. */
  ring?: ColumnRing
}

export type Analysis = {
  sampleRate: number
  dialKhz: number
  spectrogram: Spectrogram
  channels: Channel[]
  spots: Spot[]
}

export type Mode = "offline" | "live"
