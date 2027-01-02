import { applyTheme } from "@fathom/theme"
import { isThemeName, type ThemeName } from "@fathom/theme/names"
import { DisplaySettings, HelpWindow, Manual, SidePanel, SupportReport, type HelpTab } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import { useState } from "react"

import CARGO from "../../../Cargo.toml?raw"
import README from "../README.md?raw"

const VERSION = /^version = "(.+)"/m.exec(CARGO)?.[1] ?? "unknown"
/** Every task has its own part of the README. */
const MANUAL = articles(README.replace(/^### /gm, "## "), ["Verify"])

const THEME = "fathomsdr.theme"
/** The kept theme, or the system's. */
export function keptTheme(): ThemeName {
  try {
    const kept = localStorage.getItem(THEME) ?? ""
    return isThemeName(kept) ? kept : "system"
  } catch {
    return "system"
  }
}

const KEYS = [
  { title: "Playback", keys: [["Space", "Play or pause"]] },
  { title: "Waterfall, when it has the focus", keys: [
    ["Arrow keys", "Tune the selected receiver by one step"],
    ["Shift+arrow keys", "Tune by ten steps"],
    ["Page Up / Page Down", "Tune by ten steps"],
  ] },
] as const

const START = [
  "Press **Open recording…** and select both files of a SigMF recording, or one WAV file with I/Q. To try the app without one, open one of the samples. To hear a receiver, start this page with `fathomsdr window`.",
  "Click a signal in the waterfall. A receiver is tuned there. Press **Play** to hear it.",
  "Choose the mode that fits the signal: AM or FM for voice channels, USB or LSB for amateur voice, CW for Morse code, FM broadcast for radio stations.",
  "Drag the edges of the marked passband to make it wider or narrower. Drag its middle to retune.",
  "Add more receivers to hear several signals at once. Each has its own volume, squelch and noise filters.",
]

/** Help, in a window over the recording. It plays on. */
export function Help({ report, known, open, onClose }: { report: (version: string) => string; known?: readonly string[]; open: HelpTab | null; onClose: () => void }) {
  return (
    <HelpWindow app="FathomSDR" version={VERSION} start={START} keys={KEYS} open={open} onClose={onClose}
      manual={<Manual articles={MANUAL} storageKey="fathomsdr.help.place" />}
      about={<SupportReport make={() => report(VERSION)} known={known} name="fathomsdr-report" />} />
  )
}

export function SettingsPanel({ onClose }: { onClose: () => void }) {
  const [theme, setTheme] = useState(keptTheme)
  const choose = (name: ThemeName) => {
    applyTheme(name)
    setTheme(name)
    try { localStorage.setItem(THEME, name) } catch { /* It lasts as long as the page. */ }
  }
  return (
    <SidePanel title="Settings" onClose={onClose}>
      <DisplaySettings theme={theme} onTheme={choose} />
    </SidePanel>
  )
}
