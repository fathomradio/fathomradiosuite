import { useEffect, useRef } from "react"

export type MenuItem = {
  label: string
  /** Shortcut shown on the right, e.g. "L". */
  hint?: string
  onSelect: () => void
}

export type MenuAt = {
  x: number
  y: number
  /** Shown as the menu's heading: the call, or the frequency. */
  title: string
  items: MenuItem[]
}

/** Right-click menu. Closes on a pick, Escape, a click elsewhere, or a scroll. */
export function ContextMenu({ menu, onClose }: { menu: MenuAt | null; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!menu) return
    const away = (event: Event) => {
      if (ref.current && event.target instanceof Node && ref.current.contains(event.target)) return
      onClose()
    }
    const key = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose()
    }
    window.addEventListener("pointerdown", away, true)
    window.addEventListener("keydown", key, true)
    window.addEventListener("blur", onClose)
    window.addEventListener("resize", onClose)
    window.addEventListener("scroll", onClose, true)
    ref.current?.querySelector<HTMLButtonElement>("button")?.focus()
    return () => {
      window.removeEventListener("pointerdown", away, true)
      window.removeEventListener("keydown", key, true)
      window.removeEventListener("blur", onClose)
      window.removeEventListener("resize", onClose)
      window.removeEventListener("scroll", onClose, true)
    }
  }, [menu, onClose])
  if (!menu) return null
  // Keep the menu on screen near the right and bottom edges.
  const left = Math.min(menu.x, window.innerWidth - 220)
  const top = Math.min(menu.y, window.innerHeight - (40 + menu.items.length * 32))
  return (
    <div
      ref={ref}
      role="menu"
      aria-label={`Actions for ${menu.title}`}
      className="fixed z-50 min-w-[200px] rounded-md border border-line bg-panel py-1 text-sm shadow-lg"
      style={{ left: Math.max(4, left), top: Math.max(4, top) }}
      onContextMenu={(event) => event.preventDefault()}
    >
      <div className="px-3 pb-1 pt-0.5 font-mono text-xs text-muted">{menu.title}</div>
      {menu.items.map((item) => (
        <button
          key={item.label}
          type="button"
          role="menuitem"
          className="flex w-full items-center justify-between gap-4 px-3 py-1.5 text-left text-ink hover:bg-white/5 focus:bg-white/10 focus:outline-none"
          onClick={() => {
            onClose()
            item.onSelect()
          }}
        >
          <span>{item.label}</span>
          {item.hint ? <span className="font-mono text-xs text-muted">{item.hint}</span> : null}
        </button>
      ))}
    </div>
  )
}
