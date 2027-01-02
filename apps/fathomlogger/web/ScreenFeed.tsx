import { MapView, parseLocator, WHOLE_MAP, type Backdrop } from "@fathom/map"
import { parseRelief } from "@fathom/map/relief"
import { parseStreets } from "@fathom/map/streets"
import { useEffect, useMemo, useRef, useState } from "react"
import { flushSync } from "react-dom"
import { createRoot } from "react-dom/client"

import type { Backend, QslSource, Row } from "./api.ts"
import { readRelief, useBackdrop } from "./backdrop.ts"
import { logMap } from "./map.ts"
import { bandShown, passes, readFilter, youngEnough } from "./mapfilter.ts"
import { cellsOf, projectionFor, readDisplay, readProjection, readViews } from "./mapview.ts"
import type { RosterRow } from "./rules.ts"
import { PICTURE_EVERY, screenLines, standAlone } from "./screens.ts"
import { readStreets } from "./streets.ts"

type Shown = {
  contacts: Row[]
  spots: RosterRow[]
  markOf: (spot: RosterRow) => string | null
  tuned: (spot: RosterRow) => boolean
  radioBand: string | null
  home?: string | null
  own?: string | null
  sources: () => QslSource[]
  /** A kept view, or null for the whole map. */
  view: number | null
}

/** The map as the operator set it up under Display, drawn outside the window. */
function drawMap({ contacts, spots, tuned, radioBand, home, own, sources, view }: Shown, backdrop?: Backdrop): string {
  const now = Date.now()
  const filter = readFilter()
  const band = bandShown(filter, radioBand)
  const data = logMap(
    contacts.filter((c) => passes(filter.modes, band, c) && youngEnough(filter.days, c, now)),
    spots.filter((s) => passes(filter.modes, band, s)),
    sources(), home, now, own, (s) => tuned(s as RosterRow),
  )
  const display = readDisplay()
  const kept = view === null ? undefined : readViews()[view]
  // Not in the page, so that it cannot take a key or a name from the map there.
  const place = document.createElement("div")
  const root = createRoot(place)
  try {
    flushSync(() => root.render(
      <MapView
        rows={data.rows}
        projection={kept?.projection ?? projectionFor(readProjection(), data.home)}
        view={kept?.view ?? WHOLE_MAP}
        utc={new Date(now)}
        home={data.home}
        backdrop={backdrop}
        display={display}
        cells={cellsOf(data.rows, display, data.home, now)}
        cellPrecision={display.cells.precision}
      />,
    ))
    const svg = place.querySelector("svg")
    return svg ? standAlone(new XMLSerializer().serializeToString(svg)) : ""
  } finally {
    root.unmount()
  }
}

/** What the screens have behind the map. The choices are read anew for each picture, as they are for the map. */
function useScreenBackdrop(on: boolean, home: string | null | undefined, view: number | null, backend: Pick<Backend, "streetTile">, offline: boolean): Backdrop | undefined {
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    if (!on) return
    setNow(new Date())
    const every = setInterval(() => setNow(new Date()), PICTURE_EVERY * 1000)
    return () => clearInterval(every)
  }, [on])
  const [street, relief, kept, chosen] = [JSON.stringify({ ...readStreets(), on: on && readStreets().on }), JSON.stringify({ ...readRelief(), on: on && readRelief().on }), JSON.stringify(view === null ? null : (readViews()[view] ?? null)), readProjection()]
  const setup = useMemo(() => {
    const at = home ? parseLocator(home)?.center : undefined
    const saved = view === null ? undefined : readViews()[view]
    return { home: at, street: parseStreets(street), relief: parseRelief(relief), projection: saved?.projection ?? projectionFor(chosen, at), view: saved?.view ?? WHOLE_MAP }
    // The texts stand for the choices, so that nothing is painted twice.
  }, [street, relief, kept, chosen, home, view])
  return useBackdrop({ ...setup, now, backend, offline }).backdrop
}

/** Hands the map and the list to the other screens while they are on. Shows nothing here. */
export function ScreenFeed({ backend, map, offline, report, ...shown }: Shown & { backend: Pick<Backend, "screensShow" | "streetTile">; map: boolean; offline: boolean; report: (problem: string) => void }) {
  const now = useRef(shown)
  now.current = shown
  const backdrop = useRef<Backdrop>(undefined)
  backdrop.current = useScreenBackdrop(map, shown.home, shown.view, backend, offline)
  const sent = useRef("")
  const lines = useMemo(() => screenLines(shown.spots, shown.markOf), [shown.spots, shown.markOf])
  const latest = useRef(lines)
  latest.current = lines
  const tell = useRef(report)
  tell.current = report
  useEffect(() => {
    let live = true
    const send = () => {
      let picture: string | null = null
      try {
        if (map) picture = drawMap(now.current, backdrop.current)
      } catch (e) {
        tell.current(`The map for the other screens could not be drawn: ${String(e)}`)
      }
      // The same picture is not sent again.
      const fresh = picture && picture !== sent.current ? picture : null
      backend.screensShow(fresh, latest.current).then(() => { if (fresh) sent.current = fresh }, (e) => live && tell.current(String(e)))
    }
    // Not at once: React draws nothing outside the window while an effect runs.
    const first = setTimeout(send, 0)
    const every = setInterval(send, PICTURE_EVERY * 1000)
    return () => { live = false; clearTimeout(first); clearInterval(every) }
  }, [backend, map, shown.view])
  // The list does not wait for the next picture.
  useEffect(() => {
    const soon = setTimeout(() => void backend.screensShow(null, lines).catch(() => {}), 500)
    return () => clearTimeout(soon)
  }, [backend, lines])
  return null
}
