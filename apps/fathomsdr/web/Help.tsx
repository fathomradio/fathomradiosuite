import { applyTheme } from "@fathom/theme"
import { isThemeName, THEME_GROUPS, themeLabel, type ThemeName } from "@fathom/theme/names"
import { Button, dismissOnBackdrop, InternetList, KeyList, Manual, SupportReport } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import { useRef, useState } from "react"

import CARGO from "../Cargo.toml?raw"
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

const KEYS = [{ title: "On the waterfall", keys: [
  ["Arrow keys", "Tune the selected receiver by one step"],
  ["Shift+arrow keys", "By ten steps"],
  ["Page Up / Page Down", "By ten steps"],
] }] as const

/** The manual, in a window beside the recording. It plays on. */
export function Help({ report, known }: { report: (version: string) => string; known?: readonly string[] }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [theme, setTheme] = useState(keptTheme)
  const choose = (name: string) => {
    if (!isThemeName(name)) return
    applyTheme(name)
    setTheme(name)
    try { localStorage.setItem(THEME, name) } catch { /* It lasts as long as the page. */ }
  }
  return (
    <>
      <Button size="sm" variant="ghost" className="ml-auto" onClick={() => dialog.current?.showModal()}>Help</Button>
      <dialog ref={dialog} aria-label="Help" className="fixed inset-y-0 right-0 left-auto m-0 h-full max-h-none w-[36rem] max-w-full overflow-y-auto border-l border-line bg-panel p-4 text-ink backdrop:bg-black/40"
        {...dismissOnBackdrop}>
        <div className="sticky -top-4 z-10 mb-4 flex items-center justify-between gap-3 border-b border-line bg-panel py-3">
          <h2 className="font-semibold">Help</h2>
          <Button size="sm" variant="ghost" onClick={() => dialog.current?.close()}>Close</Button>
        </div>
        <div className="flex flex-col gap-6">
          <Manual articles={MANUAL} storageKey="fathomsdr.help.place" />
          <label className="flex items-center gap-2 text-sm">Theme
            <select className="h-8 rounded-md border border-line bg-abyss px-2" value={theme} onChange={e => choose(e.target.value)}>
              {THEME_GROUPS.map(g => (
                <optgroup key={g.label} label={g.label}>{g.themes.map(t => <option key={t} value={t}>{themeLabel(t)}</option>)}</optgroup>
              ))}
            </select>
          </label>
          <KeyList app="FathomSDR" groups={KEYS} />
          <section>
            <h3 className="mb-2 font-medium">Network activity</h3>
            <InternetList app="FathomSDR" />
          </section>
          <SupportReport make={() => report(VERSION)} known={known} name="fathomsdr-report" />
        </div>
      </dialog>
    </>
  )
}
