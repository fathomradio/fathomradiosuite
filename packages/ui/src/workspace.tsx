import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react"

import { Button } from "./button"
import { cn } from "./cn"
import { OwnWindow } from "./own-window"
import { change, drop, dropAt, FLOAT_LEAST, inPlace, moved, PLACES, resize, shift, type Drop, type Panel, type PanelSet, type Place, type Side, type Workspace } from "./panels.ts"

type Shared<Id extends string> = { set: PanelSet<Id>; all: Workspace<Id>; onChange: (next: Workspace<Id>) => void }
type ViewProps<Id extends string> = Shared<Id> & {
  draw: (id: Id) => ReactNode
  /** What to say when nothing is shown, such as which button shows a panel again. */
  empty?: string
}

/** Pulled this far, it is a pull and not a click. */
const SLACK = 6

/** Every panel that is shown: docked, floating over the others or in a window of its own. */
export function WorkspaceView<Id extends string>({ set, all, onChange, draw, empty = "Every panel is hidden." }: ViewProps<Id>) {
  const area = useRef<HTMLDivElement>(null)
  const [target, setTarget] = useState<Drop<Id> | null>(null)
  const size = () => ({ w: area.current?.clientWidth ?? 1000, h: area.current?.clientHeight ?? 600 })
  const over = (id: Id, x: number, y: number) => {
    const box = area.current!.getBoundingClientRect()
    const docked = [...area.current!.querySelectorAll<HTMLElement>("[data-docked]")].map((node) => {
      const b = node.getBoundingClientRect()
      return { id: node.dataset.panel as Id, x: b.left - box.left, y: b.top - box.top, w: b.width, h: b.height }
    })
    return dropAt(all, id, docked, x - box.left, y - box.top, size())
  }
  const pull = { over: (id: Id, x: number, y: number) => setTarget(over(id, x, y)), end: (id: Id, x: number, y: number, keep: boolean) => {
    const at = keep ? over(id, x, y) : null
    setTarget(null)
    if (at) onChange(drop(all, id, at))
  } }
  const column = (place: Place) => inPlace(all, place).map((p) => <PanelFrame key={p.id} panel={p} set={set} all={all} onChange={onChange} size={size} pull={pull}>{draw(p.id)}</PanelFrame>)
  const [left, middle, right, bottom, float] = PLACES.map(([place]) => (place === "window" ? [] : column(place))) as ReactNode[][]
  const edge = (side: Side) => <Edge side={side} all={all} area={() => area.current!.getBoundingClientRect()} onChange={onChange} />
  const windows = inPlace(all, "window")
  const nothing = !left!.length && !middle!.length && !right!.length && !bottom!.length
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {windows.map((p) => (
        <OwnWindow key={p.id} title={set.name(p.id)} box={p.screen} onBox={(screen) => onChange(change(all, p.id, { screen }))} onClose={() => onChange(change(all, p.id, { place: set.usual.panels.find((u) => u.id === p.id)!.place }))}>{draw(p.id)}</OwnWindow>
      ))}
      <div ref={area} aria-label="Workspace" role="group" className="relative flex min-h-0 flex-1 flex-col overflow-hidden">
        <div className="flex min-h-0 flex-1">
          {left!.length > 0 && <><div className="flex min-h-0 min-w-0 flex-col" style={middle!.length || right!.length ? { width: `${all.left}%` } : { flex: 1 }}>{left}</div>{(middle!.length > 0 || right!.length > 0) && edge("left")}</>}
          {middle!.length > 0 && <div className="flex min-h-0 min-w-0 flex-1 flex-col">{middle}</div>}
          {right!.length > 0 && <>{middle!.length > 0 && edge("right")}<div className="flex min-h-0 min-w-0 flex-col" style={middle!.length ? { width: `${all.right}%` } : { flex: 1 }}>{right}</div></>}
          {nothing && <p className="px-4 py-6 text-sm text-muted">{float!.length || windows.length ? "" : empty}</p>}
        </div>
        {bottom!.length > 0 && <>{edge("bottom")}<div className="flex min-h-0" style={{ height: `${all.bottom}%` }}>{bottom}</div></>}
        {float}
        {target && <div aria-hidden data-drop={target.place} className="pointer-events-none absolute z-[5] rounded border-2 border-amber bg-amber/20" style={{ left: target.box.x, top: target.box.y, width: target.box.w, height: target.box.h }} />}
      </div>
    </div>
  )
}

/** The border of a column. It is pulled, or moved with the arrow keys. */
function Edge<Id extends string>({ side, all, area, onChange }: { side: Side; all: Workspace<Id>; area: () => DOMRect; onChange: (next: Workspace<Id>) => void }) {
  const at = (e: PointerEvent) => {
    const box = area()
    return side === "left" ? (100 * (e.clientX - box.left)) / box.width : side === "right" ? (100 * (box.right - e.clientX)) / box.width : (100 * (box.bottom - e.clientY)) / box.height
  }
  const [less, more] = side === "left" ? ["ArrowLeft", "ArrowRight"] : side === "right" ? ["ArrowRight", "ArrowLeft"] : ["ArrowDown", "ArrowUp"]
  return (
    <div role="separator" tabIndex={0} aria-label={`Size of the ${side} part`} aria-orientation={side === "bottom" ? "horizontal" : "vertical"} aria-valuenow={Math.round(all[side])} aria-valuemin={12} aria-valuemax={45}
      className={cn("shrink-0 touch-none bg-line hover:bg-amber focus-visible:bg-amber", side === "bottom" ? "h-1 cursor-row-resize" : "w-1 cursor-col-resize")}
      onPointerDown={(e) => { e.preventDefault(); e.currentTarget.setPointerCapture(e.pointerId) }}
      onPointerMove={(e) => e.currentTarget.hasPointerCapture(e.pointerId) && onChange(resize(all, side, at(e)))}
      onKeyDown={(e) => {
        if (e.key !== less && e.key !== more) return
        e.preventDefault()
        e.stopPropagation()
        onChange(resize(all, side, all[side] + (e.key === more ? 2 : -2)))
      }} />
  )
}

type Pull<Id extends string> = { over: (id: Id, x: number, y: number) => void; end: (id: Id, x: number, y: number, keep: boolean) => void }

function PanelFrame<Id extends string>({ panel: p, set, all, onChange, size, pull, children }: Shared<Id> & { panel: Panel<Id>; size: () => { w: number; h: number }; pull: Pull<Id>; children: ReactNode }) {
  const floats = p.place === "float"
  const held = useRef<{ x: number; y: number; pulled: boolean } | null>(null)
  const [pulled, setPulled] = useState(false)
  const frame = useRef<HTMLElement>(null)
  const name = set.name(p.id)
  const nudge = (e: KeyboardEvent) => {
    const step = { ArrowLeft: [-20, 0], ArrowRight: [20, 0], ArrowUp: [0, -20], ArrowDown: [0, 20] }[e.key]
    if (!step || !floats) return
    e.preventDefault()
    e.stopPropagation()
    onChange(moved(all, p.id, p.x + step[0]!, p.y + step[1]!, size()))
  }
  // The browser changes the size of the box. Keep what it was left at.
  const keepSize = () => {
    const box = frame.current
    if (!floats || p.rolled || !box) return
    const [w, h] = [Math.max(FLOAT_LEAST.w, box.offsetWidth), Math.max(FLOAT_LEAST.h, box.offsetHeight)]
    if (w !== p.w || h !== p.h) onChange(change(all, p.id, { w, h }))
  }
  const letGo = (e: { clientX: number; clientY: number }, keep: boolean) => {
    const was = held.current
    held.current = null
    setPulled(false)
    if (was?.pulled && !floats) pull.end(p.id, e.clientX, e.clientY, keep)
  }
  const stop = useRef(letGo)
  useEffect(() => {
    stop.current = letGo
  })
  useEffect(() => {
    if (!pulled) return
    const key = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return
      e.stopPropagation()
      stop.current({ clientX: 0, clientY: 0 }, false)
    }
    window.addEventListener("keydown", key, true)
    return () => window.removeEventListener("keydown", key, true)
  }, [pulled])
  return (
    <section ref={frame} data-panel={p.id} data-docked={floats ? undefined : ""} aria-label={`${name} panel`} tabIndex={-1} onPointerUp={keepSize}
      className={cn("flex min-h-0 min-w-0 flex-col", floats ? "absolute z-[4] max-h-full max-w-full overflow-hidden rounded border border-line bg-panel shadow-lg" : "border-line [&:not(:first-child)]:border-t", !floats && !p.rolled && "flex-1", floats && !p.rolled && "resize", pulled && "opacity-60")}
      style={floats ? { left: p.x, top: p.y, width: p.w, height: p.rolled ? undefined : p.h } : undefined}>
      <header className="flex shrink-0 items-center gap-1 border-b border-line bg-wash px-2 text-xs">
        <h2 tabIndex={floats ? 0 : undefined} title={floats ? "Pull it, or move it with the arrow keys" : "Pull it to another part of the workspace"}
          className="min-w-0 flex-1 cursor-move touch-none select-none truncate py-1 font-medium" onKeyDown={nudge}
          onPointerDown={(e) => {
            if (e.button !== 0) return
            held.current = floats ? { x: e.clientX - p.x, y: e.clientY - p.y, pulled: true } : { x: e.clientX, y: e.clientY, pulled: false }
            e.currentTarget.setPointerCapture(e.pointerId)
          }}
          onPointerMove={(e) => {
            const from = held.current
            if (!from) return
            if (floats) return onChange(moved(all, p.id, e.clientX - from.x, e.clientY - from.y, size()))
            if (!from.pulled && Math.hypot(e.clientX - from.x, e.clientY - from.y) < SLACK) return
            from.pulled = true
            setPulled(true)
            pull.over(p.id, e.clientX, e.clientY)
          }}
          onPointerUp={(e) => letGo(e, true)} onPointerCancel={(e) => letGo(e, false)}>{name}</h2>
        <PlaceChoice label={`Place of ${name}`} className="h-6" value={p.place} onChange={(place) => onChange(change(all, p.id, { place }))} />
        <Button size="sm" variant="ghost" className="h-6 px-1.5 text-xs" aria-expanded={!p.rolled} aria-label={`${p.rolled ? "Open" : "Collapse"} ${name}`} title={p.rolled ? "Open" : "Collapse"} onClick={() => onChange(change(all, p.id, { rolled: !p.rolled }))}>{p.rolled ? "▸" : "▾"}</Button>
        <Button size="sm" variant="ghost" className="h-6 px-1.5 text-xs" aria-label={`Hide ${name}`} title="Hide" onClick={() => onChange(change(all, p.id, { shown: false }))}>×</Button>
      </header>
      {!p.rolled && <div className="flex min-h-0 flex-1 flex-col overflow-auto">{children}</div>}
    </section>
  )
}

function PlaceChoice({ label, value, className, onChange }: { label: string; value: Place; className?: string; onChange: (place: Place) => void }) {
  return (
    <select aria-label={label} className={cn("rounded border border-line bg-panel text-xs", className)} value={value} onChange={(e) => onChange(e.target.value as Place)}>
      {PLACES.map(([place, text]) => <option key={place} value={place}>{text}</option>)}
    </select>
  )
}

/** Which panels are shown and where. `without` says what is shown while the workspace is off. */
export function ArrangePanels<Id extends string>({ set, all, onChange, without }: Shared<Id> & { without: string }) {
  return (
    <section className="@container text-sm">
      <label className="flex items-start gap-2">
        <input type="checkbox" role="switch" className="mt-1" aria-checked={all.on} checked={all.on} onChange={(e) => onChange({ ...all, on: e.target.checked })} />
        <span>Several panels at once<span className="block text-xs text-muted">{without}</span></span>
      </label>
      <ul className="mt-2">
        {all.panels.map((p) => (
          <li key={p.id} className="flex flex-wrap items-center gap-2 border-t border-line py-1">
            <label className="flex min-w-40 items-center gap-2 @max-[23rem]:w-full"><input type="checkbox" checked={p.shown} onChange={(e) => onChange(change(all, p.id, { shown: e.target.checked, rolled: false }))} />{set.name(p.id)}</label>
            <PlaceChoice label={`Where ${set.name(p.id)} stands`} className="h-7 text-sm" value={p.place} onChange={(place) => onChange(change(all, p.id, { place }))} />
            {([-1, 1] as const).map((by) => (
              <Button key={by} size="sm" variant="ghost" className="h-7" aria-label={`Move ${set.name(p.id)} ${by < 0 ? "earlier" : "later"}`} onClick={() => onChange(shift(all, p.id, by))}>{by < 0 ? "↑" : "↓"}</Button>
            ))}
          </li>
        ))}
      </ul>
      <Button size="sm" variant="outline" className="mt-2" onClick={() => onChange({ ...set.usual, on: all.on })}>Reset panel layout</Button>
      <p className="mt-1 text-xs text-muted">Pull the heading of a panel to another part, or choose the part here. Pull the border between two parts to change their size. A panel in its own window can stand on another screen.</p>
    </section>
  )
}
