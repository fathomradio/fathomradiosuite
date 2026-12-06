// HF and 6 m bands for the band buttons. Each opens on the CW end of the band,
// or wherever the operator last left it.

export type Band = { name: string; lowKhz: number; highKhz: number; cwKhz: number }

export const BANDS: Band[] = [
  { name: "160", lowKhz: 1_800, highKhz: 2_000, cwKhz: 1_820 },
  { name: "80", lowKhz: 3_500, highKhz: 4_000, cwKhz: 3_525 },
  { name: "60", lowKhz: 5_330, highKhz: 5_407, cwKhz: 5_351.5 },
  { name: "40", lowKhz: 7_000, highKhz: 7_300, cwKhz: 7_025 },
  { name: "30", lowKhz: 10_100, highKhz: 10_150, cwKhz: 10_110 },
  { name: "20", lowKhz: 14_000, highKhz: 14_350, cwKhz: 14_025 },
  { name: "17", lowKhz: 18_068, highKhz: 18_168, cwKhz: 18_080 },
  { name: "15", lowKhz: 21_000, highKhz: 21_450, cwKhz: 21_025 },
  { name: "12", lowKhz: 24_890, highKhz: 24_990, cwKhz: 24_900 },
  { name: "10", lowKhz: 28_000, highKhz: 29_700, cwKhz: 28_025 },
  { name: "6", lowKhz: 50_000, highKhz: 54_000, cwKhz: 50_090 },
  // Usually through a transverter: its button shows once an offset is set.
  { name: "2", lowKhz: 144_000, highKhz: 148_000, cwKhz: 144_050 },
]

/** The band a frequency is in, or "" outside the amateur bands listed here. */
export function bandOf(khz: number): string {
  return BANDS.find((band) => khz >= band.lowKhz && khz <= band.highKhz)?.name ?? ""
}

export type BandMemory = Record<string, number>

/** Where a band button goes: the last frequency used there, if it is still in the band. */
export function bandTarget(name: string, memory: BandMemory): number | null {
  const band = BANDS.find((candidate) => candidate.name === name)
  if (!band) return null
  const last = memory[name]
  if (typeof last === "number" && last >= band.lowKhz && last <= band.highKhz) return last
  return band.cwKhz
}

/** Remember the dial for its band. Returns the same object when nothing changed. */
export function rememberBand(memory: BandMemory, khz: number): BandMemory {
  const band = bandOf(khz)
  if (!band || memory[band] === khz) return memory
  return { ...memory, [band]: khz }
}
