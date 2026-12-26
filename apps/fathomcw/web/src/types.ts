import type { ColumnRing } from "./column-ring"

export type TimedChar = {
  ch: string
  timeSec: number
}

/** One kind of element: how many, and their length and spread in dits. */
export type Lengths = { count: number; mean: number; spread: number }

/** How evenly a station is keyed. */
export type Keying = {
  /** How it seems to be keyed. Null when that is unclear. */
  style?: "machine" | "keyer" | "semiAutomatic" | "straightKey" | null
  ditS: number
  /** Start and length of each key-down, in seconds of the audio. */
  marks: [number, number][]
  dits: Lengths
  dahs: Lengths
  inside: Lengths
  between: Lengths
  words: Lengths
}

export type Channel = {
  id: number
  frequencyHz: number
  wpm: number
  snrDb: number
  text: string
  chars?: TimedChar[]
  callsigns: string[]
  /** Measured only when asked for. */
  keying?: Keying | null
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
  /** Confirmed earlier but not heard recently, or no longer in the passband. */
  stale?: boolean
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
  /**
   * dB the rows' noise reads above the FFT's own bins, where long FFTs keep
   * the loudest bin of each group. Taken off the painter's noise estimate,
   * so the noise reference does not move with the FFT size.
   */
  noiseBiasDb?: number
}

export type Analysis = {
  sampleRate: number
  dialKhz: number
  spectrogram: Spectrogram
  channels: Channel[]
  spots: Spot[]
}

export type Mode = "offline" | "live"
