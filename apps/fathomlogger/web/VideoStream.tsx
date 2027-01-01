import { Button } from "@fathom/ui"
import { useCallback, useEffect, useMemo, useRef, useState, type ComponentProps } from "react"

import type { Backend, ScreenLine, VideoPlayer, VideoTv, VideoView } from "./api.ts"
import { ScreenFeed } from "./ScreenFeed.tsx"
import { SCREENS_EVERY } from "./screens.ts"
import { HERE, paintVideo, portOf, readVideo, REDRAW_MS, saveVideo, VIDEO_RATES, VIDEO_SIZES, type VideoSetup } from "./video.ts"

/** The stream as the operator set it up. It runs as long as the window is open. */
export function useVideo(backend: Backend) {
  const [setup, setSetup] = useState(readVideo)
  const [view, setView] = useState<VideoView | null>(null)
  const [tvs, setTvs] = useState<VideoTv[]>([])
  const [problem, setProblem] = useState("")
  /** Counts the addresses that were asked for, so that each is made once. */
  const [fresh, setFresh] = useState(0)
  const made = useRef(0)
  const { on, lines, rate, address, port } = setup
  const lookTvs = useCallback(() => backend.videoTvs().then(setTvs, () => setTvs([])), [backend])
  useEffect(() => {
    setProblem("")
    if (!on) {
      setView(null)
      setTvs([])
      void backend.videoStop().catch(() => {})
      return
    }
    let live = true
    let every = 0
    const look = () => void backend.videoView().then((v) => live && setView(v), (e) => live && setProblem(String(e)))
    // A TV that answers slowly is not asked again meanwhile.
    let asking = false
    const both = () => {
      look()
      if (asking || address === HERE) return
      asking = true
      void lookTvs().finally(() => { asking = false })
    }
    setTvs([])
    const renew = fresh !== made.current
    made.current = fresh
    backend.videoStart({ lines, rate }, `${address}:${port}`, renew).then(() => {
      if (!live) return
      look()
      every = window.setInterval(both, SCREENS_EVERY * 1000)
    }, (e) => live && setProblem(String(e)))
    return () => { live = false; clearInterval(every) }
  }, [backend, on, lines, rate, address, port, fresh, lookTvs])
  const choose = (part: Partial<VideoSetup>) => {
    const next = { ...setup, ...part }
    saveVideo(next)
    setSetup(next)
  }
  return { setup, choose, view, tvs, lookTvs, problem: problem || view?.problem || "", setProblem, renew: () => setFresh((n) => n + 1) }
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

const DOING: Record<NonNullable<VideoTv["doing"]>, string> = { starting: "is starting", playing: "shows the map", paused: "is paused", stopped: "has stopped" }

/** Finds TVs and tells them to show the map. */
function TvPart({ backend, video }: { backend: Backend; video: VideoState }) {
  const { setup, tvs, lookTvs } = video
  const [found, setFound] = useState<VideoPlayer[] | null>(null)
  const [busy, setBusy] = useState("")
  const [problem, setProblem] = useState("")
  const run = (what: string, work: () => Promise<unknown>) => {
    setBusy(what)
    setProblem("")
    void work().catch((e) => setProblem(String(e))).then(lookTvs).finally(() => setBusy(""))
  }
  return (
    <div role="group" aria-label="TVs on your network" className="flex flex-col items-start gap-2">
      <p>TVs on your network<span className="block text-xs text-muted">For TVs and players that take video over DLNA. Turn the TV on first. It may ask whether this computer is allowed.</span></p>
      {tvs.map((tv) => (
        <p key={tv.id} role="status" className="flex flex-wrap items-center gap-2">{tv.name} {tv.doing ? DOING[tv.doing] : "does not answer"}
          <Button size="sm" variant="outline" aria-label={`Stop showing on ${tv.name}`} disabled={!!busy} onClick={() => run("stop", () => backend.videoTvStop(tv.id))}>Stop showing</Button></p>
      ))}
      {tvs.length > 1 && <Button size="sm" variant="outline" disabled={!!busy} onClick={() => run("stop", () => backend.videoTvStop(null))}>Stop on all TVs</Button>}
      <Button size="sm" variant="outline" disabled={!!busy} onClick={() => run("look", async () => setFound(await backend.videoLook(setup.address)))}>{busy === "look" ? "Looking…" : found ? "Look again" : "Look for TVs"}</Button>
      {found?.length === 0 && <p role="status">No TV answered. Check that it is on, that it is on the same network, and that DLNA or media sharing is on in its settings.</p>}
      {!!found?.length && (
        <ul className="flex flex-col gap-2">
          {found.map((p) => (
            <li key={p.id} className="flex flex-wrap items-center gap-2">
              <span>{p.name} <span className="text-xs text-muted">{[p.model, p.address].filter(Boolean).join(", ")}</span></span>
              <Button size="sm" aria-label={`Show the map on ${p.name}`} disabled={!!busy || tvs.some((t) => t.id === p.id && t.doing === "playing")} onClick={() => run(p.id, () => backend.videoPlay(p.id))}>{busy === p.id ? "Starting…" : "Show the map"}</Button>
            </li>
          ))}
        </ul>
      )}
      {problem && <p role="alert" className="text-amber">{problem}</p>}
    </div>
  )
}

/** The switch, size and addresses of the stream. */
export function VideoSection({ backend, video, field }: { backend: Backend; video: VideoState; field: string }) {
  const { setup, choose, view, problem, renew } = video
  const [copied, setCopied] = useState("")
  const [own, setOwn] = useState<string[]>([])
  useEffect(() => void backend.videoAddresses().then(setOwn, () => setOwn([])), [backend])
  // A chosen address stays in the list when this computer has lost it.
  const offered = own.includes(setup.address) || setup.address === HERE ? own : [setup.address, ...own]
  const copy = useCallback((text: string) => void navigator.clipboard.writeText(text).then(() => setCopied(text), () => setCopied("")), [])
  return (
    <div role="group" aria-label="Map as video" className="flex flex-col gap-2 border-t border-line pt-4">
      <label className="flex items-start gap-2">
        <input type="checkbox" role="switch" className="mt-1" aria-checked={setup.on} checked={setup.on} onChange={(e) => choose({ on: e.target.checked })} />
        <span>Map as video
          <span className="block text-xs text-muted">For a TV on your network, or a program on this computer such as VLC or OBS Studio. It shows the map and the spot list, without sound, while this window is open.</span>
        </span>
      </label>
      <label className="flex flex-col gap-1">Who can play it
        <select className={field} value={setup.address} onChange={(e) => choose({ address: e.target.value })}>
          <option value={HERE}>Programs on this computer only</option>
          {offered.map((a) => <option key={a} value={a}>TVs and players on my network, at {a}</option>)}
        </select>
        {setup.address !== HERE && <span className="text-xs text-muted">TVs cannot play encrypted video from this computer, so it goes over your network unencrypted. Anybody there who learns the address below can watch the map and the spot list. Use this at home and not on a shared network.</span>}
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
        <label className="flex items-center gap-2">Port
          <input key={setup.port} className={`${field} w-24`} inputMode="numeric" defaultValue={setup.port} title="1024 to 65535. Change it only when a program or a firewall needs another one."
            onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
            onBlur={(e) => {
              const port = portOf(e.target.value.trim())
              if (port === null) e.target.value = String(setup.port)
              else if (port !== setup.port) choose({ port })
            }} />
        </label>
      </div>
      {problem && <p role="alert" className="text-amber">{problem}</p>}
      {view && (
        <>
          {setup.address !== HERE && <TvPart key={setup.address} backend={backend} video={video} />}
          <p role="status">{view.watching === 0 ? "On, nobody is watching" : view.watching === 1 ? "On, 1 player is watching" : `On, ${view.watching} players are watching`}</p>
          <dl className="flex flex-col gap-2">
            {([["Stream (MPEG-TS)", view.stream], ["Playlist (HLS)", view.list]] as const).map(([name, url]) => (
              <div key={name}>
                <dt className="text-muted">{name}</dt>
                <dd className="flex flex-wrap items-center gap-2"><span className="min-w-0 select-text font-mono text-xs [overflow-wrap:anywhere]">{url}</span>
                  <Button size="sm" variant="ghost" aria-label={`Copy the address: ${name}`} onClick={() => copy(url)}>{copied === url ? "Copied" : "Copy"}</Button></dd>
              </div>
            ))}
          </dl>
          <p className="text-xs text-muted">Open one of the two in the program or player. The address stays the same after a restart. A new one shuts out those that know the old one.</p>
          <Button size="sm" variant="outline" className="self-start" onClick={renew}>Make a new address</Button>
        </>
      )}
    </div>
  )
}
