import { lazy, Suspense } from "react"
import { Button, HelpWindow, type HelpTab } from "@fathom/ui"

import { windowZoom } from "../zoom"

/** The whole README, so it is only fetched when it is opened. */
const HelpManual = lazy(() => import("./HelpManual"))

const SHORTCUTS: [string, string][] = [
  ["Up / Down", "Select the next station up or down the band. Tunes the radio too, if single clicks tune (Settings, Spots and alerts)"],
  ["Enter", "Tune the radio to the selected station"],
  ["Esc", "Stop transmitting, close the window on top, or drop the selection"],
  ["Left / Right", "Tune 10 Hz down or up. With Shift, 50 Hz"],
  ["[ / ]", "Previous or next band"],
  ["L", "Play the audio of the selected station, or stop it"],
  ["Ctrl+Up / Ctrl+Down", "Widen or narrow the audio filter"],
  ["C", "Copy the selected call to the clipboard"],
  ["R", "Start or stop recording"],
  ["M", "Save the selected station or the tuned frequency to Memories"],
  ["W", "Mark the selected call as worked, for contest duplicates"],
  ["Space", "Pause or run the waterfall. With a recording open, play or pause it"],
  ["Page Up / Page Down", "Scroll the live waterfall back and forward. End returns to live"],
  ["+ / −", "Zoom the waterfall in or out"],
  ["F", "Show only the part of the band that your receiver's filter passes, or all of it"],
]

/** Keys as they work on this page. On a listener page, R and L only work on a recording opened here. */
function shortcutsFor(listener: boolean): [string, string][] {
  if (!listener) return SHORTCUTS
  return SHORTCUTS.map(([key, what]): [string, string] => {
    if (key === "L") return [key, "Play the audio of the selected station in an open recording. The listener itself sends no audio"]
    if (key === "R") return [key, "Not on a listener page. Record where the listener runs"]
    return [key, what]
  })
}

function startFor(listener: boolean, desktop: boolean) {
  return [
    "Open **Settings**, then **Radio**, and choose your radio. Its frequency then shows here, and a click can tune it. Without a radio link, type the frequency at the top.",
    listener
      ? "The listener is receiving already. To decode a file in this tab instead, press **Recording** and open it."
      : "Press **Live**. Under **Input**, choose the audio input your radio is connected to, and press **Start listening**.",
    "Morse signals show as bright traces on the waterfall. Their callsigns appear beside them and in **Spots** as soon as they are decoded.",
    "Click a station to select it. Its text runs below the waterfall. **Play audio** lets you hear that station alone, and **Tune** moves the radio there.",
    listener
      ? "In **Settings**, under **Station**, see the callsign the listener reports with, and set up a watch list for alerts."
      : desktop
        ? "In **Settings**, under **Station**, enter your callsign. A watch list there alerts you to stations you wait for."
        : "In **Settings**, under **Station**, set up a watch list for alerts.",
    "To learn Morse, press **Practice**. It never transmits.",
  ]
}

export function HelpOverlay({ open, at = null, version, onClose, onDiagnostics, listener = false, desktop = true }: {
  open: boolean
  at?: HelpTab | null
  version?: string
  onClose: () => void
  onDiagnostics: () => void
  listener?: boolean
  desktop?: boolean
}) {
  if (!open) return null
  return (
    <HelpWindow
      app="FathomCW" version={version} open={at} onClose={onClose} desktop={windowZoom !== null}
      start={startFor(listener, desktop)}
      manual={<Suspense fallback={<p className="text-muted">Opening the manual…</p>}><HelpManual /></Suspense>}
      keys={[{ title: "FathomCW", keys: shortcutsFor(listener) }]}
      about={
        <section className="flex flex-col items-start gap-2">
          <h3 className="font-medium">Diagnostics</h3>
          <p className="text-muted">Shows what the decoder, the radio link and the spot port are doing. Send it with a problem report.</p>
          <Button size="sm" variant="outline" onClick={onDiagnostics}>Open diagnostics…</Button>
        </section>
      }
    />
  )
}
