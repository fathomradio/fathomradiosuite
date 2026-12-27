import { lazy, Suspense, useEffect, useRef, useState } from "react"
import { useDialogFocus } from "./use-dialog-focus"
import { Button } from "@fathom/ui"
import { InternetList, KeyList, PICTURE_KEYS, ZOOM_KEYS } from "@fathom/ui"
import { windowPicture } from "../window-picture"
import { windowZoom } from "../zoom"

/** The whole README, so it is only fetched when it is opened. */
const HelpManual = lazy(() => import("./HelpManual"))

const SHORTCUTS: [string, string][] = [
  ["↑ / ↓", "Next station up or down the band. Tunes the radio too when single clicks tune (Settings → Spots)"],
  ["Enter", "Tune the radio to the followed station"],
  ["Esc", "Stop following; close a panel"],
  ["← / →", "Nudge the radio's dial (or the dial label without a radio) 10 Hz; Shift for 50 Hz"],
  ["L", "Listen to the followed station (live, or while a recording plays)"],
  ["Ctrl+↑ / Ctrl+↓", "Widen / narrow the Listen slice (50 to 3000 Hz; 20 to 700 Hz on a playing recording)"],
  ["C", "Copy the followed call, to paste into your logger"],
  ["R", "Start or stop recording"],
  ["PgUp / PgDn", "Scroll the live waterfall back and forward; End returns to live"],
  ["Space", "Play or pause a recording (Recording mode); pause or run the waterfall (Live)"],
  ["+ / −", "Zoom the waterfall in or out"],
  ["F", "Fit to filter on/off: show only the part of the band your receiver's filter passes"],
  ["[ / ]", "Previous or next band (with a radio)"],
  ["B", "Bookmark the followed station (or the tuned frequency)"],
  ["W", "Mark the followed call worked (contest dupes)"],
  ["S", "Settings"],
  ["?", "This help"],
]

/** Keys as they work on this page. On a listener page, R and L only work on a recording opened here. */
function shortcutsFor(listener: boolean): [string, string][] {
  if (!listener) return SHORTCUTS
  return SHORTCUTS.map(([key, what]): [string, string] => {
    if (key === "L") return [key, "Listen to the followed station while a recording plays (the listener sends no audio)"]
    if (key === "R") return [key, "Not on a listener page: record where the listener runs"]
    return [key, what]
  })
}

export function HelpOverlay({
  open,
  onClose,
  listener = false,
  desktop = true,
}: {
  open: boolean
  onClose: () => void
  listener?: boolean
  desktop?: boolean
}) {
  const dialogRef = useRef<HTMLElement>(null)
  const pressedBackdrop = useRef(false)
  const [manual, setManual] = useState(false)
  useDialogFocus(open, dialogRef)
  useEffect(() => {
    if (!open) return
    const onKey = (event: KeyboardEvent) => {
      const typing = event.target instanceof HTMLInputElement
      if (event.key === "Escape" || (event.key === "?" && !typing)) {
        event.stopPropagation()
        event.preventDefault()
        onClose()
      }
    }
    window.addEventListener("keydown", onKey, true)
    return () => window.removeEventListener("keydown", onKey, true)
  }, [open, onClose])
  if (!open) return null
  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
      onMouseDown={(event) => {
        pressedBackdrop.current = event.target === event.currentTarget
      }}
      onClick={(event) => {
        // Close on a full click on the backdrop, not a drag that ends there.
        if (pressedBackdrop.current && event.target === event.currentTarget) onClose()
      }}
    >
      <section ref={dialogRef} role="dialog" aria-modal="true" tabIndex={-1} aria-label="Help" className="max-h-full w-full max-w-2xl overflow-auto rounded-lg border border-line bg-abyss p-5 shadow-2xl">
        <div className="sticky -top-5 z-10 mb-3 flex items-center gap-2 border-b border-line bg-abyss py-3">
          <div role="group" aria-label="Help" className="flex gap-1">
            {([[false, "Quick start and shortcuts"], [true, "Manual"]] as const).map(([which, name]) => (
              <button key={name} type="button" aria-pressed={manual === which} className={`rounded-md border px-3 py-1 text-sm ${manual === which ? "border-line text-ink" : "border-transparent text-muted hover:text-ink"}`} onClick={() => setManual(which)}>{name}</button>
            ))}
          </div>
          <Button variant="ghost" size="sm" className="ml-auto" aria-label="Close help" onClick={onClose}>
            Close
          </Button>
        </div>
        {manual ? <Suspense fallback={<p className="text-sm text-muted">Opening the manual…</p>}><HelpManual /></Suspense> : <>
        <h2 className="mb-2 text-base font-semibold">Quick start</h2>
        <ol className="mb-5 list-decimal space-y-1 pl-5 text-sm text-ink/90">
          <li>Settings → Radio: pick your radio so the dial follows it and clicks can tune it.</li>
          <li>
            {listener
              ? "Live: the listener is already capturing. Recording opens a recording file in this tab instead."
              : "Live: choose the radio's audio (or I/Q) input and press Start."}
          </li>
          <li>Calls appear on the waterfall and in Spots. Click one, or use ↑ / ↓, to follow it.</li>
          <li>
            {listener
              ? "Settings → Station: the call the listener spots as (set with its --call option), and a watch list for alerts."
              : desktop
                ? "Settings → Station: your call for the logger feed, and a watch list for alerts."
                : "Settings → Station: a watch list for alerts. The logger feed runs in the desktop app and on the Linux listener."}
          </li>
        </ol>
        <KeyList app="FathomCW" groups={[{ title: "Keys", keys: shortcutsFor(listener) }, ...(windowZoom ? [{ title: "Window", keys: [...ZOOM_KEYS, ...(windowPicture ? PICTURE_KEYS : [])] }] : [])]} />
        <p className="mt-2 mb-5 text-xs text-muted">Keys are ignored while you type in a box.</p>
        <h2 className="mb-2 text-sm font-medium">What uses the internet</h2>
        <InternetList app="FathomCW" />
        </>}
      </section>
    </div>
  )
}
