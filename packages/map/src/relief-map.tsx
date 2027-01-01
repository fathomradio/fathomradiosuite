import { useEffect, useMemo, useRef, useState } from "react"

import type { LatLon } from "./geo.ts"
import type { Projection } from "./projection.ts"
import { EARTH_ATTRIBUTION, isFromSpace, paintRelief, RELIEF_ATTRIBUTION, reliefNow, type Pictures, type Raster, type ReliefChoice, type ReliefStyle } from "./relief.ts"
import type { Backdrop } from "./street-map.tsx"
import { WHOLE_MAP, type ViewState } from "./view.ts"

export interface ReliefMapOptions {
  choice: ReliefChoice
  projection: Projection
  view: ViewState
  home?: LatLon
  now: Date
  /** Points of the picture to one side. */
  width?: number
}

/** The map must rest this long before it is painted anew. */
const REST_MS = 120

async function read(address: string, channels: number): Promise<Raster> {
  const image = new Image()
  image.src = address
  await image.decode()
  const [width, height] = [image.naturalWidth, image.naturalHeight]
  const canvas = document.createElement("canvas")
  // In strips, since a canvas of the whole world is a lot of memory.
  const strip = 256
  canvas.width = width
  canvas.height = strip
  const to = canvas.getContext("2d", { willReadFrequently: true })
  if (!to) throw new Error("This window cannot read a picture")
  const data = new Uint8Array(width * height * channels)
  for (let top = 0; top < height; top += strip) {
    const rows = Math.min(strip, height - top)
    to.drawImage(image, 0, -top)
    const points = to.getImageData(0, 0, width, rows).data
    for (let n = 0, out = top * width * channels; n < width * rows; n++) for (let c = 0; c < channels; c++) data[out++] = points[n * 4 + c]!
  }
  canvas.width = canvas.height = 0
  return { width, height, channels, data }
}

const kept: { heights?: Promise<Pictures>; earth?: Promise<Pictures> } = {}
/** From the files of the app itself, once for each of the two. */
function pictures(style: ReliefStyle): Promise<Pictures> {
  const kind = isFromSpace(style) ? "earth" : "heights"
  return (kept[kind] ??= (kind === "earth"
    ? read(new URL("./relief-data/earth.webp", import.meta.url).href, 3).then((earth) => ({ earth }))
    : Promise.all([read(new URL("./relief-data/heights.webp", import.meta.url).href, 1), read(new URL("./relief-data/light.webp", import.meta.url).href, 1)]).then(([heights, light]) => ({ heights, light }))
  ).catch((e: unknown) => {
    // The next try reads it again.
    delete kept[kind]
    throw e
  }))
}

function picture(of: Pictures, style: ReliefStyle, projection: Projection, view: ViewState, size: number): string {
  const canvas = document.createElement("canvas")
  canvas.width = canvas.height = size
  const to = canvas.getContext("2d")
  if (!to) return ""
  to.putImageData(new ImageData(paintRelief(of, style, projection, view, size), size, size), 0, 0)
  // Smaller than PNG. What is clear beside a round map turns black, and the map cuts it off.
  return canvas.toDataURL("image/jpeg", 0.92)
}

const placed = ({ center, zoom }: ViewState) => ({ left: center.x - 1 / zoom, top: center.y - 1 / zoom, size: 2 / zoom })

/**
 * Relief or the picture from space behind the map, as `MapView` takes it, on
 * every projection. It is read from the files of the app. While the map moves,
 * the last one and a coarse one of the whole world stand in.
 */
export function useRelief({ choice, projection, view, home, now, width = 800 }: ReliefMapOptions): { backdrop?: Backdrop; problem: string } {
  const style = reliefNow(choice, home, now)
  const [shown, setShown] = useState<{ key: string; world: string; near?: { at: ViewState; href: string } }>()
  const [problem, setProblem] = useState("")
  const key = `${style} ${JSON.stringify(projection)}`
  const latest = useRef(shown)
  latest.current = shown
  useEffect(() => {
    if (!choice.on) return
    let live = true
    const rest = setTimeout(() => {
      pictures(style).then((of) => {
        if (!live) return
        const world = latest.current?.key === key ? latest.current.world : picture(of, style, projection, WHOLE_MAP, width)
        setShown({ key, world, near: view.zoom > 1 ? { at: view, href: picture(of, style, projection, view, width) } : undefined })
        setProblem("")
      }, (e: unknown) => live && setProblem(`The background cannot be read: ${e instanceof Error ? e.message : String(e)}`))
    }, latest.current ? REST_MS : 0)
    return () => {
      live = false
      clearTimeout(rest)
    }
    // `key` stands for the style and the projection.
  }, [choice.on, key, view, width])
  return useMemo(() => {
    if (!choice.on) return { problem: "" }
    // One of another projection would be in the wrong place.
    if (shown?.key.slice(shown.key.indexOf(" ")) !== key.slice(key.indexOf(" "))) return { problem }
    const images = [{ z: 0, x: 0, y: 0, ...placed(WHOLE_MAP), href: shown.world }]
    if (shown.near) images.push({ z: 1, x: 0, y: 0, ...placed(shown.near.at), href: shown.near.href })
    return { problem, backdrop: { images, labels: [], ink: "", halo: "", bleed: 0, brightness: choice.brightness, attribution: isFromSpace(shown.key.split(" ")[0] as ReliefStyle) ? EARTH_ATTRIBUTION : RELIEF_ATTRIBUTION } }
  }, [choice.on, choice.brightness, shown, key, problem])
}
