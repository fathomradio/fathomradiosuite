// The broadcast stations found, kept on this device.

export const BANDS = {
  fm: { name: "FM, every 100 kHz", fm: true },
  "fm-200": { name: "FM, every 200 kHz (Americas)", fm: true },
  am: { name: "AM, every 9 kHz", fm: false },
  "am-10": { name: "AM, every 10 kHz (Americas)", fm: false },
} as const
export type Band = keyof typeof BANDS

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
