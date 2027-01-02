import { Button, HelpWindow, Manual, SupportReport, type HelpTab } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import { useState } from "react"

import CARGO from "../../../Cargo.toml?raw"
import README from "../README.md?raw"

const VERSION = /^version = "(.+)"/m.exec(CARGO)?.[1] ?? "unknown"
/** Every task has its own part of the README. */
const MANUAL = articles(README.replace(/^### /gm, "## "), ["Verify"])

const KEYS = [
  { title: "List of passes, when it has the focus", keys: [["Up / Down", "Previous or next pass"], ["Page Up / Page Down", "Move by ten passes"], ["Home / End", "First or last pass"]] },
  { title: "Map, when it has the focus", keys: [["Arrow keys", "Move the map"], ["+ / −", "Zoom in or out"], ["0", "Show the whole map"]] },
] as const

const START = [
  "Open **Settings** and enter **My grid square**, so passes are worked out for your location.",
  "Press **Open orbital data…** and choose a TLE or OMM file. The desktop app can also download it for you.",
  "Select a pass in the list on the left. The map shows the ground track, and the right side shows when and where the satellite rises, peaks and sets.",
  "Point your antenna where the satellite rises. Under **Transmitters**, select a downlink to see the frequency to tune to, corrected for Doppler.",
  "Use **Filters** to show only higher passes, your favorites, or satellites your radio can work.",
]

/** Help, in a window over the map. */
export function Help({ report, known, folder, open, onClose }: {
  report: (version: string) => string
  known?: readonly string[]
  folder?: { path: string; show: () => Promise<unknown> } | null
  open: HelpTab | null
  onClose: () => void
}) {
  const [said, setSaid] = useState("")
  return (
    <HelpWindow app="FathomSatellite" version={VERSION} start={START} keys={KEYS} open={open} onClose={onClose}
      manual={<Manual articles={MANUAL} storageKey="fathomsatellite.help.place" />}
      about={<>
        {folder && (
          <section className="flex flex-col items-start gap-2">
            <h3 className="font-medium">Data folder</h3>
            <p className="text-muted">Downloads and settings are kept in <code className="font-mono text-xs [overflow-wrap:anywhere]">{folder.path}</code></p>
            <Button size="sm" variant="outline" onClick={() => void folder.show().then(() => setSaid(""), (e: Error) => setSaid(e.message))}>Open data folder</Button>
            {said && <p role="status" className="text-xs text-muted">{said}</p>}
          </section>
        )}
        <SupportReport make={() => report(VERSION)} known={known} name="fathomsatellite-report" />
      </>} />
  )
}
