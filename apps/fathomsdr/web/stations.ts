// The broadcast stations found, kept on this device.

export const BANDS = {
  fm: { name: "FM, every 100 kHz", low: 87e6, high: 108.5e6 },
  "fm-200": { name: "FM, every 200 kHz (Americas)", low: 87e6, high: 108.5e6 },
  am: { name: "AM, every 9 kHz", low: 500e3, high: 1750e3 },
  "am-10": { name: "AM, every 10 kHz (Americas)", low: 500e3, high: 1750e3 },
  sw: { name: "Shortwave, every 5 kHz", low: 2300e3, high: 26.1e6 },
} as const
export type Band = keyof typeof BANDS
/** The band to offer for a receiver that is at `hz`. */
export const bandAt = (hz: number): Band => (isFm(hz) ? "fm" : hz > BANDS.am.high ? "sw" : "am")

export interface Station { hz: number; snrDb: number; stereo: boolean; atCenter: boolean }

const KEY = "fathom.sdr.stations"
const MAX = 500

/** FM stands far above AM, so one frequency tells which it is. */
export const isFm = (hz: number) => hz > 30e6

export const stationName = (hz: number) => (isFm(hz) ? `${(hz / 1e6).toFixed(1)} MHz` : `${Math.round(hz / 1e3)} kHz`)

/** Put what a search found in place of the old stations between `low` and `high`. */
export function merge(old: readonly Station[], found: readonly Station[], low: number, high: number): Station[] {
  const kept = old.filter(s => s.hz < low || s.hz > high)
  return [...kept, ...found].sort((a, b) => a.hz - b.hz).slice(0, MAX)
}

export function readStations(store: Pick<Storage, "getItem"> = localStorage): Station[] {
  try {
    const list: unknown = JSON.parse(store.getItem(KEY) ?? "[]")
    if (!Array.isArray(list)) return []
    const good = (list as Partial<Station>[]).filter(s => s && Number.isFinite(s.hz) && s.hz! > 0 && Number.isFinite(s.snrDb))
    return good.slice(0, MAX).map(s => ({ hz: s.hz!, snrDb: s.snrDb!, stereo: s.stereo === true, atCenter: s.atCenter === true }))
  } catch {
    return []
  }
}

export function saveStations(list: readonly Station[], store: Pick<Storage, "setItem"> = localStorage) {
  try {
    store.setItem(KEY, JSON.stringify(list))
  } catch { /* A full store only means they are not kept. */ }
}

/** Which stations have room for their name on the picture: the tuned ones, then the strongest. `room` is in the unit of `at`. */
export function named<T extends Station & { at: number }>(list: readonly T[], tuned: ReadonlySet<number>, room: number): (T & { named: boolean })[] {
  const taken: number[] = []
  const first = [...list].sort((a, b) => Number(tuned.has(b.hz)) - Number(tuned.has(a.hz)) || b.snrDb - a.snrDb)
  const chosen = new Set(first.filter(s => taken.every(at => Math.abs(at - s.at) >= room) && taken.push(s.at)).map(s => s.hz))
  return list.map(s => ({ ...s, named: chosen.has(s.hz) }))
}
