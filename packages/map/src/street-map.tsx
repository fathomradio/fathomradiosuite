import { useEffect, useMemo, useRef, useState } from "react"

import type { LatLon } from "./geo.ts"
import type { Projection } from "./projection.ts"
import { paintTile, parentTile, readTile, streetLabels, STREET_STYLES, STREETS_ATTRIBUTION, styleNow, tileKey, tilesInView, type PlacedTile, type StreetChoice, type StreetLabel, type StreetStyle, type StreetTile, type TileId } from "./streets.ts"
import type { ViewState } from "./view.ts"

/** What lies under everything else on the map. */
export interface Backdrop {
  images: (PlacedTile & { href: string })[]
  labels: StreetLabel[]
  ink: string
  halo: string
  /** How far a picture reaches past its tile, as a part of the tile. */
  bleed: number
  /** 1 is the usual. */
  brightness: number
  attribution: string
}

export interface StreetMapOptions {
  choice: StreetChoice
  projection: Projection
  view: ViewState
  home?: LatLon
  now: Date
  /** Screen pixels that the map is wide. */
  width?: number
  /**
   * Bring a tile, from wherever the app gets it, or null when it cannot be
   * had now. Keep the function between renders.
   */
  load: (tile: TileId) => Promise<Uint8Array | null>
}

const PIXELS = 768
const MARGIN = 2
/** Tiles and pictures kept in memory. */
const KEPT = 80
/** At once. */
const LOADS = 4
/** The map must rest this long before it asks. */
const REST_MS = 200
const AGAIN_MS = 60_000

function remember<T>(all: Map<string, T>, key: string, value: T) {
  all.delete(key)
  all.set(key, value)
  for (const old of all.keys()) {
    if (all.size <= KEPT) break
    all.delete(old)
  }
}

function picture(tile: StreetTile, style: StreetStyle, z: number): string {
  const canvas = document.createElement("canvas")
  canvas.width = canvas.height = PIXELS + 2 * MARGIN
  const to = canvas.getContext("2d")
  if (!to) return ""
  paintTile(to, tile, style, PIXELS, MARGIN, z)
  return canvas.toDataURL("image/png")
}

/**
 * The street map for the view, as `MapView` takes it, and how many tiles are
 * missing or could not be had. Nothing is loaded while the choice is off.
 */
export function useStreetMap({ choice, projection, view, home, now, width = 700, load }: StreetMapOptions): { backdrop?: Backdrop; missing: number; problem: string } {
  const tiles = useRef(new Map<string, StreetTile>())
  const pictures = useRef(new Map<string, string>())
  const failed = useRef(new Map<string, number>())
  const [loaded, setLoaded] = useState(0)
  const [problem, setProblem] = useState("")
  const style = styleNow(choice, home, now)
  const wanted = useMemo(() => (choice.on ? tilesInView(projection, view, width) : []), [choice.on, projection, view, width])
  const keys = wanted.map(tileKey).join(" ")

  useEffect(() => {
    // Another source may have what the last one did not.
    failed.current.clear()
    setProblem("")
  }, [load, choice.on])

  useEffect(() => {
    let live = true
    const lacking = () => wanted.filter((t) => !tiles.current.has(tileKey(t)) && Date.now() - (failed.current.get(tileKey(t)) ?? 0) > AGAIN_MS)
    const queue = lacking()
    if (!queue.length) return
    const work = async () => {
      for (let next = queue.shift(); next && live; next = queue.shift()) {
        const key = tileKey(next)
        try {
          const bytes = await load({ z: next.z, x: next.x, y: next.y })
          if (bytes) remember(tiles.current, key, readTile(bytes))
          else failed.current.set(key, Date.now())
          if (live) setProblem("")
        } catch (e) {
          failed.current.set(key, Date.now())
          if (live) setProblem(e instanceof Error ? e.message : String(e))
        }
        if (live) setLoaded((n) => n + 1)
      }
    }
    const rest = setTimeout(() => void Promise.all(Array.from({ length: LOADS }, work)), REST_MS)
    return () => {
      live = false
      clearTimeout(rest)
    }
    // The names of the tiles stand for them.
  }, [keys, load])

  return useMemo(() => {
    if (!choice.on) return { missing: 0, problem: "" }
    const images = new Map<string, Backdrop["images"][number]>()
    const put = (at: PlacedTile) => {
      const tile = tiles.current.get(tileKey(at))
      if (!tile) return false
      const name = `${style} ${tileKey(at)}`
      const href = pictures.current.get(name) ?? picture(tile, style, at.z)
      remember(pictures.current, name, href)
      remember(tiles.current, tileKey(at), tile)
      images.set(`${tileKey(at)} ${at.left}`, { ...at, href })
      return true
    }
    let missing = 0
    const shown: { at: PlacedTile; tile: StreetTile }[] = []
    for (const at of wanted) {
      if (put(at)) {
        shown.push({ at, tile: tiles.current.get(tileKey(at))! })
        continue
      }
      missing++
      // Until it comes, a coarser one stands in.
      for (let up = 1; up <= at.z; up++) {
        const parent = parentTile(at, up)!
        if (put(parent)) {
          shown.push({ at: parent, tile: tiles.current.get(tileKey(parent))! })
          break
        }
      }
    }
    const once = [...new Map(shown.map((s) => [`${tileKey(s.at)} ${s.at.left}`, s])).values()]
    const { ink, halo } = STREET_STYLES[style]
    const backdrop = images.size
      ? { images: [...images.values()].sort((a, b) => a.z - b.z), labels: choice.names ? streetLabels(once, view, width) : [], ink, halo, bleed: MARGIN / PIXELS, brightness: choice.brightness, attribution: STREETS_ATTRIBUTION }
      : undefined
    return { backdrop, missing, problem }
  }, [choice.on, choice.names, choice.brightness, style, wanted, view, width, loaded, problem])
}
