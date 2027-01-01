// SPDX-License-Identifier: GPL-2.0-or-later
import { CircleHelp, Settings } from "lucide-react"
import { useEffect, useState, type ReactNode } from "react"

import { Button } from "./button"
import { cn } from "./cn"
import { clockText } from "./clock.ts"

/** The Fathom mark on its own backing, so it reads on light and dark pages. */
function Mark() {
  return (
    <svg viewBox="0 0 48 48" className="size-6 shrink-0" aria-hidden>
      <rect width="48" height="48" rx="9" fill="#080F18" />
      <path fill="#F0A202" d="M3 8 16 3v34L3 44zm17-5h25l-6 10H20zm0 15h16l-6 10H20z" />
    </svg>
  )
}

/**
 * The time in the same words in every app. UTC unless `local`. With `onLocal`
 * a press changes between the two. `at` shows another time than now, in ms.
 */
export function Clock({ at, local = false, onLocal, seconds = true, className }: { at?: number; local?: boolean; onLocal?: (local: boolean) => void; seconds?: boolean; className?: string }) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (at !== undefined) return
    const timer = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(timer)
  }, [at])
  const text = clockText(at ?? now, { local, seconds })
  const look = cn("whitespace-nowrap font-mono text-sm tabular-nums text-ink", className)
  if (!onLocal) return <span className={look} aria-label="Clock">{text}</span>
  return (
    <button type="button" aria-label={`Clock, ${text}`} className={cn(look, "min-h-6 rounded px-1 hover:bg-wash")} title={local ? "Show UTC" : "Show local time"} onClick={() => onLocal(!local)}>{text}</button>
  )
}

type Props = {
  /** `FathomLogger`. */
  app: string
  /** Shown beside the name when the data is made up. Says what is made up. */
  preview?: string
  /** A `Clock`, right after the name. */
  clock: ReactNode
  /** What only this app has: frequency, mode, start and stop. */
  children?: ReactNode
  /** The app's own windows, such as Map or Recordings. They come before Help. */
  actions?: ReactNode
  helpOpen: boolean
  onHelp: () => void
  settingsOpen: boolean
  onSettings: () => void
  className?: string
}

/**
 * The top bar of every app: name, clock, the app's own controls, then Help and
 * Settings, which stay in the top right corner however the rest wraps.
 */
export function AppBar({ app, preview, clock, children, actions, helpOpen, onHelp, settingsOpen, onSettings, className }: Props) {
  return (
    <header className={cn("flex items-start gap-3 border-b border-line bg-panel px-4 py-2", className)}>
      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-2">
        <h1 className="flex min-h-8 items-center gap-2 text-base font-semibold"><Mark />{app}</h1>
        {preview && <span className="rounded-md border border-line px-2 py-0.5 text-xs font-medium text-muted" title={preview}>Preview</span>}
        {clock}
        {children}
        {actions && <div className="ml-auto flex max-w-full flex-wrap items-center gap-1">{actions}</div>}
      </div>
      <div className="flex shrink-0 items-center gap-1">
        <Button size="sm" variant="ghost" className="max-sm:px-2" aria-label="Help" aria-haspopup="dialog" aria-expanded={helpOpen} title="Help (?)" onClick={onHelp}>
          <CircleHelp className="size-4" aria-hidden /><span className="max-sm:hidden">Help</span>
        </Button>
        <Button size="sm" variant="ghost" className="max-sm:px-2" aria-label="Settings" aria-haspopup="dialog" aria-expanded={settingsOpen} title="Settings (S)" onClick={onSettings}>
          <Settings className="size-4" aria-hidden /><span className="max-sm:hidden">Settings</span>
        </Button>
      </div>
    </header>
  )
}
