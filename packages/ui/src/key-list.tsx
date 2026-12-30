// SPDX-License-Identifier: GPL-2.0-or-later
import { useEffect, useState } from "react"
import { createPortal } from "react-dom"
import { Button } from "./button"

export type KeyGroup = { title: string; keys: readonly (readonly [key: string, what: string])[] }

/** Keys every window has that can be zoomed. */
export const ZOOM_KEYS = [
  ["Ctrl++ / Ctrl+−", "Draw the window's contents larger or smaller"],
  ["Ctrl+0", "Back to 100 %"],
] as const

function Groups({ groups, paper = false }: { groups: readonly KeyGroup[]; paper?: boolean }) {
  return groups.map((group) => (
    <section key={group.title} className="mb-4 break-inside-avoid">
      <h3 className="mb-1 text-sm font-medium">{group.title}</h3>
      <dl className="grid grid-cols-[max-content_1fr] gap-x-4 gap-y-1 text-sm">
        {group.keys.map(([key, what]) => (
          <div key={key} className="contents">
            <dt className={paper ? "font-mono" : "font-mono text-amber"}>{key}</dt>
            <dd>{what}</dd>
          </div>
        ))}
      </dl>
    </section>
  ))
}

/** The keys of an app, and a button that prints them and nothing else. */
export function KeyList({ app, groups }: { app: string; groups: readonly KeyGroup[] }) {
  const [printing, setPrinting] = useState(false)
  useEffect(() => {
    if (!printing) return
    const done = () => setPrinting(false)
    window.addEventListener("afterprint", done)
    window.print()
    return () => window.removeEventListener("afterprint", done)
  }, [printing])
  return (
    <div>
      <Groups groups={groups} />
      <Button size="sm" variant="outline" onClick={() => setPrinting(true)}>Print keyboard shortcuts</Button>
      {printing &&
        createPortal(
          <div className="hidden bg-white p-4 text-black print:block">
            <style>{"@media print { body > :not([data-print-keys]) { display: none !important } }"}</style>
            <h2 className="mb-3 text-lg font-semibold">Keys of {app}</h2>
            <Groups groups={groups} paper />
          </div>,
          printRoot(),
        )}
    </div>
  )
}

/** One place beside the app, so the rest can be left off the paper. */
function printRoot(): HTMLElement {
  const there = document.querySelector<HTMLElement>("body > [data-print-keys]")
  if (there) return there
  const made = document.createElement("div")
  made.dataset.printKeys = ""
  return document.body.appendChild(made)
}
