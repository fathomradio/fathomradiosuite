import { Button } from "@fathom/ui"
import { useCallback, useEffect, useMemo, useRef, useState, type ComponentProps } from "react"

import type { Backend, ScreenLine, VideoView } from "./api.ts"
import { ScreenFeed } from "./ScreenFeed.tsx"
import { SCREENS_EVERY } from "./screens.ts"
import { paintVideo, readVideo, REDRAW_MS, saveVideo, VIDEO_RATES, VIDEO_SIZES, type VideoSetup } from "./video.ts"

/** The stream as the operator set it up. It runs as long as the window is open. */
export function useVideo(backend: Backend) {
  const [setup, setSetup] = useState(readVideo)
  const [view, setView] = useState<VideoView | null>(null)
  const [problem, setProblem] = useState("")
  /** Counts the addresses that were asked for, so that each is made once. */
  const [fresh, setFresh] = useState(0)
  const made = useRef(0)
  const { on, lines, rate } = setup
  useEffect(() => {
    setProblem("")
    if (!on) {
      setView(null)
      void backend.videoStop().catch(() => {})
      return
    }
    let live = true
    let every = 0
    const look = () => void backend.videoView().then((v) => live && setView(v), (e) => live && setProblem(String(e)))
    const renew = fresh !== made.current
    made.current = fresh
    backend.videoStart({ lines, rate }, renew).then(() => {
      if (!live) return
      look()
      every = window.setInterval(look, SCREENS_EVERY * 1000)
    }, (e) => live && setProblem(String(e)))
    return () => { live = false; clearInterval(every) }
  }, [backend, on, lines, rate, fresh])
  const choose = (part: Partial<VideoSetup>) => {
    const next = { ...setup, ...part }
    saveVideo(next)
    setSetup(next)
  }
  return { setup, choose, view, problem: problem || view?.problem || "", setProblem, renew: () => setFresh((n) => n + 1) }
}
export type VideoState = ReturnType<typeof useVideo>

/** Hands pictures over while somebody watches. Shows nothing here. */
export function VideoFeed({ backend, video, ...shown }: { backend: Backend; video: VideoState } & Omit<ComponentProps<typeof ScreenFeed>, "backend" | "map" | "report">) {
  const { lines, rate } = video.setup
  const tell = useRef(video.setProblem)
  tell.current = video.setProblem
  const feed = useMemo(() => {
    const last: { map: string; spots: ScreenLine[] } = { map: "", spots: [] }
    let due: ReturnType<typeof setTimeout> | undefined
    let drawn = 0
    const draw = async () => {
      due = undefined
      drawn = Date.now()
      try {
        await backend.videoShow(await paintVideo(last.map, last.spots, { lines, rate }))
        tell.current("")
      } catch (e) {
        tell.current(`The video has no new picture: ${String(e)}`)
      }
    }
    return {
      streetTile: backend.streetTile,
      async screensShow(map: string | null, spots: ScreenLine[]) {
        if (map) last.map = map
        last.spots = spots
        due ??= setTimeout(() => void draw(), Math.max(0, drawn + REDRAW_MS - Date.now()))
      },
    }
  }, [backend, lines, rate])
  return <ScreenFeed {...shown} backend={feed} map={!!video.view?.watching} report={video.setProblem} />
}

/** The switch, size and addresses of the stream. */
export function VideoSection({ video, field }: { video: VideoState; field: string }) {
  const { setup, choose, view, problem, renew } = video
  const [copied, setCopied] = useState("")
  const copy = useCallback((text: string) => void navigator.clipboard.writeText(text).then(() => setCopied(text), () => setCopied("")), [])
  return (
    <div role="group" aria-label="Map as video" className="flex flex-col gap-2 border-t border-line pt-4">
      <label className="flex items-start gap-2">
        <input type="checkbox" role="switch" className="mt-1" aria-checked={setup.on} checked={setup.on} onChange={(e) => choose({ on: e.target.checked })} />
        <span>Map as video
          <span className="block text-xs text-muted">For a program on this computer that plays or records video, such as VLC or OBS Studio. It shows the map and the spot list, without sound, while this window is open.</span>
        </span>
      </label>
      <div className="flex flex-wrap gap-3">
        <label className="flex items-center gap-2">Size
          <select className={field} value={setup.lines} onChange={(e) => choose({ lines: Number(e.target.value) })}>
            {Object.entries(VIDEO_SIZES).map(([lines, name]) => <option key={lines} value={lines}>{name}</option>)}
          </select>
        </label>
        <label className="flex items-center gap-2">Pictures in a second
          <select className={field} value={setup.rate} onChange={(e) => choose({ rate: Number(e.target.value) })}>
            {VIDEO_RATES.map((r) => <option key={r}>{r}</option>)}
          </select>
        </label>
      </div>
      {problem && <p role="alert" className="text-amber">{problem}</p>}
      {view && (
        <>
          <p role="status">{view.watching === 0 ? "On, nobody is watching" : view.watching === 1 ? "On, 1 program is watching" : `On, ${view.watching} programs are watching`}</p>
          <dl className="flex flex-col gap-2">
            {([["Stream (MPEG-TS)", view.stream], ["Playlist (HLS)", view.list]] as const).map(([name, url]) => (
              <div key={name}>
                <dt className="text-muted">{name}</dt>
                <dd className="flex flex-wrap items-center gap-2"><span className="min-w-0 select-text font-mono text-xs [overflow-wrap:anywhere]">{url}</span>
                  <Button size="sm" variant="ghost" aria-label={`Copy the address: ${name}`} onClick={() => copy(url)}>{copied === url ? "Copied" : "Copy"}</Button></dd>
              </div>
            ))}
          </dl>
          <p className="text-xs text-muted">Open one of the two in the program. The address stays the same after a restart. A new one shuts out programs that know the old one.</p>
          <Button size="sm" variant="outline" className="self-start" onClick={renew}>Make a new address</Button>
        </>
      )}
    </div>
  )
}
