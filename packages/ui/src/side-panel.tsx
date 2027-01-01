// SPDX-License-Identifier: GPL-2.0-or-later
import { useEffect, useId, useRef, type KeyboardEvent, type ReactNode } from "react"

import { dismissOnBackdrop } from "./backdrop"
import { Button } from "./button"
import { cn } from "./cn"

export type Tab<Id extends string = string> = { id: Id; label: string }

/** Tabs of a window. The arrow keys, Home and End move between them. */
export function Tabs<Id extends string>({ label, tabs, tab, onTab, panel }: { label: string; tabs: readonly Tab<Id>[]; tab: Id; onTab: (id: Id) => void; /** Id of what they show. */ panel?: string }) {
  const onKey = (e: KeyboardEvent<HTMLElement>) => {
    const at = tabs.findIndex((t) => t.id === tab)
    const to = { ArrowRight: at + 1, ArrowDown: at + 1, ArrowLeft: at - 1, ArrowUp: at - 1, Home: 0, End: tabs.length - 1 }[e.key]
    if (to === undefined) return
    e.preventDefault()
    const next = (to + tabs.length) % tabs.length
    onTab(tabs[next]!.id)
    e.currentTarget.querySelectorAll<HTMLElement>('[role="tab"]')[next]?.focus()
  }
  return (
    <div role="tablist" aria-label={label} className="flex flex-wrap gap-1" onKeyDown={onKey}>
      {tabs.map((t) => (
        <button key={t.id} type="button" role="tab" aria-selected={t.id === tab} aria-controls={panel} tabIndex={t.id === tab ? 0 : -1}
          className={cn("min-h-7 rounded-md px-3 text-xs font-medium", t.id === tab ? "bg-amber text-abyss" : "text-muted hover:bg-wash hover:text-ink")}
          onClick={() => onTab(t.id)}>{t.label}</button>
      ))}
    </div>
  )
}

type Props<Id extends string> = {
  title: string
  onClose: () => void
  /** Room for a map or a wide table. */
  wide?: boolean
  /** In the middle, for reading. Otherwise along the right edge, so the app stays in view. */
  centered?: boolean
  tabs?: readonly Tab<Id>[]
  tab?: Id
  onTab?: (id: Id) => void
  children: ReactNode
}

/**
 * A window over the app, along the right edge or in the middle. The browser
 * keeps the focus inside, closes it on Escape and gives the focus back.
 * Settings and Help of every app are drawn with it.
 */
export function Panel<Id extends string>({ title, onClose, wide = false, centered = false, tabs, tab, onTab, children }: Props<Id>) {
  const dialog = useRef<HTMLDialogElement>(null)
  const body = useId()
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null
    if (!dialog.current?.open) dialog.current?.showModal()
    dialog.current?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.focus()
    return () => before?.focus?.()
  }, [])
  // Another tab begins at its top.
  useEffect(() => { document.getElementById(body)?.scrollTo?.({ top: 0 }) }, [body, tab])
  return (
    <dialog
      ref={dialog}
      aria-label={title}
      className={cn("fixed m-0 flex max-w-full flex-col overflow-hidden border-line bg-panel p-0 text-ink backdrop:bg-black/40",
        centered ? "inset-0 m-auto h-[42rem] max-h-[92dvh] rounded-lg border" : "inset-y-0 right-0 left-auto h-full max-h-none border-l",
        wide ? "w-[68rem]" : centered ? "w-[46rem]" : "w-[34rem]")}
      onClose={onClose}
      onKeyDown={(e) => {
        // The app behind has its own use for these keys.
        if (e.key === "Escape") e.stopPropagation()
      }}
      {...dismissOnBackdrop}
    >
      <div className="flex shrink-0 flex-col gap-2 border-b border-line px-4 py-3">
        <div className="flex items-center justify-between gap-3">
          <h2 className="text-base font-semibold">{title}</h2>
          <Button variant="ghost" size="sm" title="Close (Esc)" onClick={() => dialog.current?.close()}>Close</Button>
        </div>
        {tabs && tab !== undefined && onTab && <Tabs label={`${title} sections`} tabs={tabs} tab={tab} onTab={onTab} panel={body} />}
      </div>
      <div id={body} role={tabs ? "tabpanel" : undefined} className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4 text-sm *:shrink-0">{children}</div>
    </dialog>
  )
}

/** A titled part of Settings. */
export function SettingsGroup({ title, children, className }: { title: string; children: ReactNode; className?: string }) {
  return (
    <section aria-label={title} className={cn("flex min-w-0 flex-col gap-2 border-t border-line pt-4 first:border-0 first:pt-0", className)}>
      <h3 className="font-medium">{title}</h3>
      {children}
    </section>
  )
}

/** One setting: its name, its control, and what it does where the name is not enough. */
export function SettingsRow({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="grid grid-cols-1 items-center gap-x-3 gap-y-1 min-[480px]:grid-cols-[11rem_minmax(0,1fr)]">
      <span className="text-muted">{label}</span>
      <span className="flex min-w-0 flex-wrap items-center gap-2">{children}</span>
      {hint && <span className="text-xs text-muted min-[480px]:col-start-2">{hint}</span>}
    </div>
  )
}
