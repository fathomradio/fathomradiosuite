// Slow-scan pictures: those that are coming in, and the newest ones kept.

import type { Heard } from "./api.ts"

export interface Shot {
  key: number
  /** The receiver's name for it while it is coming in. */
  picture: number | null
  /** Its format. */
  name: string
  width: number
  height: number
  /** Red, green, blue and opacity. Black where nothing came yet. */
  rgba: Uint8ClampedArray<ArrayBuffer>
  rows: number
  /** It began with a header. Otherwise its top is missing. */
  header: boolean
  offHz: number
  atMs: number
  /** Where the radio was tuned, when that is known. */
  dialHz: number | null
  /** A test signal of this program. It is not kept for the next time. */
  test: boolean
}

/** Pictures that are kept. */
export const KEEP = 12

export const isWhole = (s: Shot) => s.header && s.rows >= s.height
export const isOpen = (s: Shot) => s.picture !== null

/** Bytes of red, green and blue in base64. */
function bytes(text: string): Uint8Array {
  const raw = atob(text)
  return Uint8Array.from(raw, (c) => c.charCodeAt(0))
}

function paint(rgba: Uint8ClampedArray, width: number, first: number, text: string) {
  const rgb = bytes(text)
  let at = first * width * 4
  for (let n = 0; n + 2 < rgb.length && at < rgba.length; n += 3) {
    rgba[at++] = rgb[n]!
    rgba[at++] = rgb[n + 1]!
    rgba[at++] = rgb[n + 2]!
    rgba[at++] = 255
  }
}

/** What becomes of the pictures, oldest first. Anything else changes nothing. */
export function takePicture(shots: Shot[], heard: Heard, dialHz: number | null, test: boolean): Shot[] {
  if (heard.type === "started" || heard.type === "ended") return shots.map((s) => (isOpen(s) ? { ...s, picture: null } : s))
  if (heard.type === "picture") {
    const rgba = new Uint8ClampedArray(heard.width * heard.height * 4)
    for (let n = 3; n < rgba.length; n += 4) rgba[n] = 255
    const key = Math.max(0, ...shots.map((s) => s.key)) + 1
    const shot = { key, picture: heard.picture, name: heard.name, width: heard.width, height: heard.height, rgba, rows: 0, header: heard.header, offHz: heard.off_hz, atMs: heard.started_ms, dialHz, test }
    return [...shots.map((s) => (isOpen(s) ? { ...s, picture: null } : s)), shot].slice(-KEEP)
  }
  if (heard.type === "picture_dropped") return shots.filter((s) => s.picture !== heard.picture)
  if (heard.type !== "picture_rows" && heard.type !== "picture_done") return shots
  return shots.map((s) => {
    if (s.picture !== heard.picture) return s
    if (heard.type === "picture_rows") {
      // The same memory: it is large, and only added to.
      paint(s.rgba, s.width, heard.first, heard.rgb)
      return { ...s, rows: heard.first + (heard.rgb.length * 3) / 4 / 3 / s.width }
    }
    const rgba = new Uint8ClampedArray(s.rgba.length)
    paint(rgba, s.width, 0, heard.rgb)
    return { ...s, rgba, rows: heard.rows, offHz: heard.off_hz, picture: null }
  })
}

const BANDS: [number, number, string][] = [
  [1.8, 2, "160 m"], [3.5, 4, "80 m"], [5.25, 5.45, "60 m"], [7, 7.3, "40 m"], [10.1, 10.15, "30 m"], [14, 14.35, "20 m"], [18.068, 18.168, "17 m"],
  [21, 21.45, "15 m"], [24.89, 24.99, "12 m"], [28, 29.7, "10 m"], [50, 54, "6 m"], [144, 148, "2 m"], [420, 450, "70 cm"],
]
export const bandOf = (hz: number) => BANDS.find(([low, high]) => hz >= low * 1e6 && hz <= high * 1e6)?.[2] ?? null

const two = (n: number) => String(n).padStart(2, "0")
/** `2026-12-23 20:09`, in UTC. */
export function utcMinute(ms: number): string {
  const d = new Date(ms)
  return `${d.getUTCFullYear()}-${two(d.getUTCMonth() + 1)}-${two(d.getUTCDate())} ${two(d.getUTCHours())}:${two(d.getUTCMinutes())}`
}

/** Everything known about a picture, in one line. */
export function about(s: Shot): string {
  const band = s.dialHz === null ? null : bandOf(s.dialHz)
  const place = s.dialHz === null ? [] : [`${band ? `${band}, ` : ""}${(s.dialHz / 1e6).toFixed(3)} MHz`]
  const whole = isOpen(s) ? `${Math.round((100 * s.rows) / s.height)}%` : isWhole(s) ? "complete" : `${s.rows} of ${s.height} rows${s.header ? "" : ", the top is missing"}`
  return [...(s.test ? ["Test"] : []), s.name, `${utcMinute(s.atMs)} UTC`, ...place, whole].join(" · ")
}

/** `martin-1-20261223T200915Z.png` */
export const shotName = (s: Shot) => `${s.name.toLowerCase().replace(/[^a-z0-9]+/g, "-")}-${new Date(s.atMs).toISOString().replace(/[-:]|\.\d+/g, "")}.png`

/** The key next to `key` in `shots`, or itself at the end. */
export function nextTo(shots: Shot[], key: number, step: number): number {
  const at = shots.findIndex((s) => s.key === key)
  return shots[Math.min(shots.length - 1, Math.max(0, at + step))]?.key ?? key
}

const DB = "fathom.digital.pictures"

function open(): Promise<IDBDatabase> {
  return new Promise((done, fail) => {
    const ask = indexedDB.open(DB, 1)
    ask.onupgradeneeded = () => ask.result.createObjectStore("shots", { keyPath: "key" })
    ask.onsuccess = () => done(ask.result)
    ask.onerror = () => fail(ask.error ?? Error("no database"))
  })
}

/** The pictures of the last time, or none when this browser keeps nothing. */
export async function readShots(): Promise<Shot[]> {
  try {
    const db = await open()
    const all = await new Promise<Shot[]>((done, fail) => {
      const ask = db.transaction("shots").objectStore("shots").getAll()
      ask.onsuccess = () => done(ask.result as Shot[])
      ask.onerror = () => fail(ask.error ?? Error("not read"))
    })
    db.close()
    return all.filter((s) => s && s.rgba?.length === s.width * s.height * 4 && Number.isFinite(s.key)).slice(-KEEP)
  } catch {
    return []
  }
}

/** Keep exactly these. Pictures that are still coming in, and test pictures, are left out. */
export async function saveShots(shots: Shot[]): Promise<void> {
  try {
    const db = await open()
    const write = db.transaction("shots", "readwrite")
    const store = write.objectStore("shots")
    store.clear()
    for (const shot of shots) if (!isOpen(shot) && !shot.test) store.put(shot)
    await new Promise((done) => {
      write.oncomplete = write.onabort = write.onerror = done
    })
    db.close()
  } catch {
    // They stay for as long as the window is open.
  }
}
