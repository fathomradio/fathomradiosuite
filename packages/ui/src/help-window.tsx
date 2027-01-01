// SPDX-License-Identifier: GPL-2.0-or-later
import { useEffect, useState, type ReactNode } from "react"

import { InternetList } from "./internet-list"
import type { App, InternetUse } from "./internet"
import { KeyList, ZOOM_KEYS, type KeyGroup } from "./key-list"
import { Panel } from "./side-panel"
import { findTerms } from "./terms.ts"
import { canPicture, PICTURE_KEYS } from "./window-picture"

const TABS = [
  { id: "start", label: "Getting started" },
  { id: "manual", label: "Manual" },
  { id: "keys", label: "Keyboard shortcuts" },
  { id: "terms", label: "Radio terms" },
  { id: "about", label: "About and support" },
] as const
export type HelpTab = (typeof TABS)[number]["id"]

const COMMON: KeyGroup = {
  title: "In every Fathom app",
  keys: [
    ["?", "Keyboard shortcuts"],
    ["S", "Settings"],
    ["Esc", "Close the window on top"],
  ],
}

type Props = {
  app: App
  version?: string
  /** The first things to do, in order. `**Name**` stands out, for a button. */
  start: readonly string[]
  manual: ReactNode
  keys: readonly KeyGroup[]
  /** The window can be zoomed and photographed by the app itself. */
  desktop?: boolean
  /** Uses of the internet beyond the shared list. */
  internet?: readonly InternetUse[]
  /** Under what uses the internet. */
  internetNote?: ReactNode
  /** Facts on this copy, its report and its log. */
  about: ReactNode
  /** Where to open. Without it, where the reader was last. */
  open?: HelpTab | null
  onClose: () => void
}

/** Help, with the same parts in the same order in every app. */
export function HelpWindow({ app, version, start, manual, keys, desktop = false, internet, internetNote, about, open, onClose }: Props) {
  const kept = `${app.toLowerCase()}.help.section`
  const [tab, setTab] = useState<HelpTab>(() => open ?? TABS.find((t) => t.id === localStorage.getItem(kept))?.id ?? "start")
  useEffect(() => localStorage.setItem(kept, tab), [kept, tab])
  return (
    <Panel title="Help" centered tabs={TABS} tab={tab} onTab={setTab} onClose={onClose}>
      {tab === "start" ? (
        <ol className="flex list-decimal flex-col gap-3 pl-5 leading-relaxed">{start.map((step, i) => <li key={i} className="pl-1">{step.split("**").map((part, n) => (n % 2 ? <strong key={n} className="font-medium">{part}</strong> : part))}</li>)}</ol>
      ) : tab === "manual" ? manual : tab === "keys" ? (
        <>
          <p className="text-muted">Letter keys work while you are not typing in a field.</p>
          <KeyList app={app} groups={[...keys, COMMON, ...(desktop ? [{ title: "Window", keys: [...ZOOM_KEYS, ...(canPicture() ? PICTURE_KEYS : [])] }] : [])]} />
        </>
      ) : tab === "terms" ? <Terms /> : (
        <>
          <p><span className="font-medium">{app}</span>{version && ` ${version}`}. Free software under the GNU General Public License, version 2 or later.</p>
          {about}
          <section>
            <h3 className="mb-2 font-medium">What uses the internet</h3>
            <InternetList app={app} more={internet} />
            {internetNote && <p className="mt-2 text-muted">{internetNote}</p>}
          </section>
        </>
      )}
    </Panel>
  )
}

function Terms() {
  const [query, setQuery] = useState("")
  const found = findTerms(query)
  return (
    <>
      <input type="search" aria-label="Search radio terms" placeholder="Search radio terms" className="h-8 rounded-md border border-line bg-panel px-2 text-ink placeholder:text-muted" value={query} onChange={(e) => setQuery(e.target.value)} />
      {found.length ? (
        <dl className="grid gap-x-4 gap-y-2 min-[480px]:grid-cols-[10rem_1fr]">
          {found.map(([word, means]) => <div key={word} className="contents"><dt className="font-medium">{word}</dt><dd>{means}</dd></div>)}
        </dl>
      ) : <p className="text-muted">No term matches. The manual may explain it.</p>}
    </>
  )
}
