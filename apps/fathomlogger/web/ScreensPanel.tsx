import { Button } from "@fathom/ui"
import { useEffect, useState } from "react"

import type { Backend, PageLog, ScreenShow, ScreensView } from "./api.ts"
import { readViews } from "./mapview.ts"
import { PAGE_LOGS, screensLine, SHOWS, type ScreensSetup } from "./screens.ts"
import { VideoSection, type VideoState } from "./VideoStream.tsx"
import { spokenCode } from "./share.ts"

/** Which screens show the map and the spots, and what each one shows. */
export function ScreensPanel({ backend, setup, view, problem, video, field, onSetup, onLook }: {
  backend: Backend
  setup: ScreensSetup
  /** Null while it is off. */
  view: ScreensView | null
  problem: string
  video: VideoState
  field: string
  onSetup: (next: ScreensSetup) => void
  /** Look again at once. */
  onLook: () => void
}) {
  const [addresses, setAddresses] = useState<string[]>([])
  const [said, setSaid] = useState("")
  const [page, setPage] = useState<PageLog | null>(null)
  useEffect(() => { backend.screensAddresses().then(setAddresses, () => {}) }, [backend])
  useEffect(() => { backend.pageLog().then(setPage, () => {}) }, [backend])
  const allow = async (may: PageLog) => {
    await act(backend.pageLogAllow(may))
    // What holds now, also when it could not be saved.
    await backend.pageLog().then(setPage, () => {})
  }
  const address = setup.address || addresses[0] || ""
  const act = async (of: Promise<unknown>) => {
    setSaid("")
    try {
      await of
    } catch (e) {
      setSaid(String(e))
    }
    onLook()
  }
  const views = readViews()
  return (
    <div className="flex flex-col gap-4 text-sm">
      <p className="text-muted">Shows the map, the spot list or the log on a TV, a phone, a tablet or a second monitor, in its web browser. A screen only looks, unless you let it add contacts. It cannot tune, correct or delete anything here.</p>
      <label className="flex items-start gap-2">
        <input type="checkbox" role="switch" className="mt-1" aria-checked={setup.on} checked={setup.on} disabled={!address} onChange={(e) => onSetup({ ...setup, address, on: e.target.checked })} />
        <span>Show on other screens
          <span className="block text-xs text-muted">While this window is open. Turning it off stops every screen at once. Screens you accepted are remembered.</span>
        </span>
      </label>
      <label className="flex flex-col gap-1">Where the screens are
        <select className={field} value={address} disabled={setup.on} onChange={(e) => onSetup({ ...setup, address: e.target.value })}>
          {[...new Set([...addresses, ...(setup.address ? [setup.address] : [])])].map((a) => <option key={a} value={a}>{a.startsWith("127.") ? "On this computer, such as a second monitor" : `On this network, at ${a}`}</option>)}
        </select>
        {setup.on && <span className="text-xs text-muted">Turn it off to change this.</span>}
      </label>
      {(problem || view?.problem) && <p role="alert" className="text-amber">{problem || view?.problem}</p>}
      {view && (
        <>
          <p role="status">{screensLine(view)}</p>
          {view.asking.map((a) => (
            <div key={a.id} role="group" aria-label={`${a.name} asks to show the map`} className="flex items-center justify-between gap-2 rounded-md border border-line p-2">
              <span><strong>{a.name}</strong> at {a.from} asks</span>
              <span className="flex shrink-0 gap-2">
                <Button size="sm" variant="ghost" onClick={() => void act(backend.screensDecide(a.id, false))}>Refuse</Button>
                <Button size="sm" onClick={() => void act(backend.screensDecide(a.id, true))}>Accept</Button>
              </span>
            </div>
          ))}
          {!view.invitation ? (
            <Button size="sm" variant="outline" className="self-start" onClick={() => void act(backend.screensInvite(true))}>Add a screen…</Button>
          ) : (
            <div className="flex flex-col gap-2 rounded-md border border-line p-2">
              <p>Open this page on the screen, then type the code there:</p>
              <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
                <dt className="text-muted">Page</dt>
                <dd className="select-text font-mono [overflow-wrap:anywhere]">{view.address}</dd>
                <dt className="text-muted">Code</dt>
                <dd className="font-mono text-lg">{spokenCode(view.invitation.code)}</dd>
                {view.fingerprint && (
                  <>
                    <dt className="text-muted">Fingerprint</dt>
                    <dd className="select-text break-words font-mono text-xs">{view.fingerprint}</dd>
                  </>
                )}
              </dl>
              {view.fingerprint && <p className="text-xs text-muted">The browser warns once, because this computer made the certificate itself. Look at the certificate there and compare its SHA-256 fingerprint before you go on. Some TVs refuse such a page. Use a small computer or a tablet on the TV then.</p>}
              <p className="text-xs text-muted">Good once, for {Math.ceil(view.invitation.seconds / 60)} min.</p>
              <Button size="sm" variant="ghost" className="self-start" onClick={() => void act(backend.screensInvite(false))}>Close the code</Button>
            </div>
          )}
          {view.screens.some((s) => s.show === "log" || s.show === "write") && <p className="text-xs text-muted">A screen with the log can search all of it: calls, times, bands, modes, reports and references. It gets no names, notes or accounts.</p>}
          {view.screens.some((s) => s.show === "write") && <p className="text-xs text-muted">With <strong>{SHOWS.write}</strong>, whoever holds that screen adds contacts to your log, under your station and operator. They are sent to your services like your own.</p>}
          {view.screens.length > 0 && (
            <ul aria-label="Screens" className="flex flex-col">
              {view.screens.map((s) => (
                <li key={s.id} className="flex flex-wrap items-center gap-2 border-t border-line py-2">
                  <span className="min-w-0 flex-1 truncate">{s.name} <span className="text-xs text-muted">{s.here ? "watching" : "not there now"}</span></span>
                  <select aria-label={`What ${s.name} shows`} className={field} value={s.show} onChange={(e) => void act(backend.screensChoose(s.id, e.target.value as ScreenShow))}>
                    {Object.entries(SHOWS).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
                  </select>
                  <Button size="sm" variant="ghost" aria-label={`Remove ${s.name}`} onClick={() => void act(backend.screensRemove(s.id))}>Remove</Button>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
      <label className="flex flex-col gap-1">Part of the map
        <select className={field} value={setup.view ?? ""} onChange={(e) => onSetup({ ...setup, view: e.target.value === "" ? null : Number(e.target.value) })}>
          <option value="">The whole map</option>
          {views.map((v, i) => v && <option key={i} value={i}>{v.name || `View ${i + 1}`}</option>)}
        </select>
        <span className="text-xs text-muted">Views are saved on the map, under Map options. The bands, modes, lines and colors are the ones chosen there. The spots are the ones in the list here.</span>
      </label>
      <VideoSection backend={backend} video={video} field={field} />
      <label className="flex flex-col gap-1 border-t border-line pt-4">On the station's page
        <select className={field} value={page ?? "nothing"} disabled={!page} onChange={(e) => void allow(e.target.value as PageLog)}>
          {Object.entries(PAGE_LOGS).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
        </select>
        <span className="text-xs text-muted">The page that fathom-stationd serves to its paired devices, to operate from a phone or another room. A device also needs <strong>May use the log</strong> on the Station page. This stays on while other screens are off.</span>
      </label>
      {said && <p role="alert" className="text-amber">{said}</p>}
    </div>
  )
}
