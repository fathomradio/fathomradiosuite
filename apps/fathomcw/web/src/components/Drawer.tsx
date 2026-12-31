import { useEffect, useRef, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react"
import { useDialogFocus } from "./use-dialog-focus"
import { Button } from "@fathom/ui"

export type DrawerTab = { id: string; label: string }

/** Settings slide in over the right edge, so the waterfall keeps its height. */
export function Drawer({
  open,
  title,
  tabs = [],
  tab = "",
  onTab,
  onClose,
  children,
}: {
  open: boolean
  title: string
  /** Without tabs it is one page. */
  tabs?: DrawerTab[]
  tab?: string
  onTab?: (id: string) => void
  onClose: () => void
  children: ReactNode
}) {
  const dialogRef = useRef<HTMLElement>(null)
  useDialogFocus(open, dialogRef)
  useEffect(() => {
    if (!open) return
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented && !event.isComposing) {
        event.stopPropagation()
        onClose()
      }
    }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  }, [open, onClose])
  if (!open) return null
  // Arrow keys, Home and End move between tabs, as in any tablist.
  const onTabKey = (event: ReactKeyboardEvent<HTMLElement>) => {
    const index = tabs.findIndex((item) => item.id === tab)
    let next = -1
    if (event.key === "ArrowRight" || event.key === "ArrowDown") next = (index + 1) % tabs.length
    else if (event.key === "ArrowLeft" || event.key === "ArrowUp") next = (index - 1 + tabs.length) % tabs.length
    else if (event.key === "Home") next = 0
    else if (event.key === "End") next = tabs.length - 1
    if (next < 0) return
    event.preventDefault()
    onTab?.(tabs[next].id)
    const buttons = event.currentTarget.querySelectorAll<HTMLElement>('[role="tab"]')
    buttons[next]?.focus()
  }
  return (
    <div className="fixed inset-0 z-40 flex justify-end">
      <div className="absolute inset-0 bg-black/40" aria-hidden="true" data-testid="drawer-backdrop" onClick={onClose} />
      <section
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        tabIndex={-1}
        aria-label={title}
        className="relative flex h-full w-full max-w-[560px] flex-col border-l border-line bg-panel shadow-2xl"
      >
        <div className="flex items-center gap-3 border-b border-line px-4 py-3">
          <h2 className="text-base font-semibold">{title}</h2>
          <Button variant="ghost" size="sm" className="ml-auto"
            aria-label={`Close ${title.toLowerCase()}`}
            title="Close (Esc)"
            onClick={onClose}
          >
            Close
          </Button>
        </div>
        {tabs.length ? (
        <nav className="flex flex-wrap gap-1 border-b border-line px-3 py-2" role="tablist" aria-label={`${title} sections`} onKeyDown={onTabKey}>
          {tabs.map((item) => (
            <button
              key={item.id}
              type="button"
              role="tab"
              aria-selected={tab === item.id}
              tabIndex={tab === item.id ? 0 : -1}
              className={`rounded-md px-3 py-1.5 text-xs font-medium ${
                tab === item.id ? "bg-amber text-abyss" : "text-muted hover:bg-white/5 hover:text-ink"
              }`}
              onClick={() => onTab?.(item.id)}
            >
              {item.label}
            </button>
          ))}
        </nav>
        ) : null}
        <div className="min-h-0 flex-1 overflow-auto px-4 py-4 text-sm" role={tabs.length ? "tabpanel" : undefined}>
          {children}
        </div>
      </section>
    </div>
  )
}

/**
 * A labelled row in a settings tab, with an optional one-line hint under it.
 * The row is a plain div, not a <label>: a wrapping label forwards clicks on
 * its empty space to the first control inside, so a click beside a button or
 * checkbox would press it. Each control carries its own aria-label.
 */
export function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <div className="grid grid-cols-1 min-[480px]:grid-cols-[9.5rem_minmax(0,1fr)] items-center gap-x-3 gap-y-1 py-1.5">
      <span className="text-xs text-muted">{label}</span>
      <span className="flex flex-wrap items-center gap-2">{children}</span>
      {hint ? <span className="min-[480px]:col-start-2 text-[11px] leading-snug text-muted">{hint}</span> : null}
    </div>
  )
}

export function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <fieldset className="mb-5 mt-5 min-w-0 first:mt-0 border-t border-line pt-3">
      <legend className="pr-2 text-[11px] tracking-[0.16em] text-muted">{title.toUpperCase()}</legend>
      {children}
    </fieldset>
  )
}

export const inputClass = "h-8 max-w-full rounded-md border border-line bg-panel px-2 text-sm text-ink disabled:opacity-50"
