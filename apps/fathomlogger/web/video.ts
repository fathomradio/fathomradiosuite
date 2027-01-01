// The map and the spot list as a video stream: what the operator chose, and the
// picture that is handed over.

import type { ScreenLine, VideoShape } from "./api.ts"

const KEY = "fathomlogger.video"
/** Lines of the picture, 16 to 9, with the name people know. */
export const VIDEO_SIZES = { 480: "480p", 720: "720p", 1080: "1080p (Full HD)", 1440: "1440p", 2160: "2160p (4K)" } as const
export const VIDEO_RATES = [1, 5, 10, 15, 25, 30] as const
/** The list is drawn anew at most this often. */
export const REDRAW_MS = 2_000

/** This computer alone. A TV needs one of the private addresses. */
export const HERE = "127.0.0.1"

/** The usual port. The next free one is taken when another program has it. */
export const VIDEO_PORT = 7350
export const portOf = (text: string) => (/^\d{4,5}$/.test(text) && Number(text) >= 1024 && Number(text) <= 65535 ? Number(text) : null)

export type VideoSetup = VideoShape & { on: boolean; address: string; port: number }

export function readVideo(store: Pick<Storage, "getItem"> = localStorage): VideoSetup {
  let saved: Partial<VideoSetup> | null = null
  try {
    saved = JSON.parse(store.getItem(KEY) ?? "null")
  } catch {
    // Off, below.
  }
  const rate = VIDEO_RATES.find((r) => r === saved?.rate)
  const address = typeof saved?.address === "string" && /^\d{1,3}(\.\d{1,3}){3}$/.test(saved.address) ? saved.address : HERE
  return { on: saved?.on === true, address, port: portOf(String(saved?.port)) ?? VIDEO_PORT, lines: Object.hasOwn(VIDEO_SIZES, String(saved?.lines)) ? Number(saved!.lines) : 1080, rate: rate ?? 10 }
}
export const saveVideo = (setup: VideoSetup, store: Pick<Storage, "setItem"> = localStorage) => store.setItem(KEY, JSON.stringify(setup))

/** The encoder's width for so many lines. */
export const widthOf = (lines: number) => (lines === 480 ? 854 : (lines * 16) / 9)

type Place = { text: string; x: number; y: number; color: string; bold?: boolean }

/** The list beside the map: what is written where, for a picture `width` by `height` whose map is a square on the left. */
export function listText(lines: readonly ScreenLine[], width: number, height: number, now: Date): { size: number; places: Place[]; room: number } {
  const size = Math.round(height / 32)
  const [left, step] = [height + size, Math.round(size * 2.9)]
  const room = width - left - size
  const places: Place[] = [{ text: `Spots at ${now.toISOString().slice(11, 16)} UTC`, x: left, y: size * 1.6, color: "#9fb0c0" }]
  const most = Math.floor((height - size * 3) / step)
  lines.slice(0, most).forEach((l, n) => {
    const y = size * 3.6 + n * step
    places.push({ text: [l.call, l.mhz, l.mode].filter(Boolean).join("  "), x: left, y, color: "#e8edf2", bold: true })
    places.push({ text: [l.place, l.why].filter(Boolean).join(" \u00b7 "), x: left, y: y + size * 1.15, color: l.why ? "#f0b429" : "#9fb0c0" })
  })
  if (!lines.length) places.push({ text: "No spots now", x: left, y: size * 3.6, color: "#9fb0c0" })
  return { size, places, room }
}

/** Paints the map and the list, and gives the picture as a PNG data address. */
export async function paintVideo(map: string, lines: readonly ScreenLine[], shape: VideoShape, now = new Date()): Promise<string> {
  const [width, height] = [widthOf(shape.lines), shape.lines]
  const canvas = document.createElement("canvas")
  canvas.width = width
  canvas.height = height
  // Without see-through points the picture is smaller.
  const to = canvas.getContext("2d", { alpha: false })
  if (!to) throw new Error("This window cannot draw the video")
  to.fillStyle = "#0b1016"
  to.fillRect(0, 0, width, height)
  if (map) {
    const image = new Image()
    image.src = `data:image/svg+xml,${encodeURIComponent(map.replace("<svg ", `<svg width="${height}" height="${height}" `))}`
    await image.decode()
    to.drawImage(image, 0, 0, height, height)
  }
  const { size, places, room } = listText(lines, width, height, now)
  for (const p of places) {
    to.fillStyle = p.color
    to.font = `${p.bold ? "600 " : ""}${p.bold ? size : Math.round(size * 0.8)}px sans-serif`
    to.fillText(p.text, p.x, p.y, room)
  }
  return canvas.toDataURL("image/png")
}
