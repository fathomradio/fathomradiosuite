import { Button, cn } from "@fathom/ui"
import { useRef, type KeyboardEvent, type PointerEvent, type ReactNode } from "react"

import { BUTTONS, change, FLOAT_LEAST, inPlace, moveButton, moved, PANELS, PLACES, resize, shift, USUAL, USUAL_BUTTONS, type Buttons, type Panel, type PanelId, type Place, type Side, type Workspace } from "./workspace.ts"

export const panelName = (id: PanelId) => PANELS.find(([p]) => p === id)![1]

/** Every panel that is shown, docked in a column or floating over them. */
export function WorkspaceView({ all, onChange, draw }: { all: Workspace; onChange: (next: Workspace) => void; draw: (id: PanelId) => ReactNode }) {
  const area = useRef<HTMLDivElement>(null)
  const size = () => ({ w: area.current?.clientWidth ?? 1000, h: area.current?.clientHeight ?? 600 })
  const column = (place: Place) => inPlace(all, place).map((p) => <PanelFrame key={p.id} panel={p} all={all} onChange={onChange} size={size}>{draw(p.id)}</PanelFrame>)
  const [left, middle, right, bottom, float] = PLACES.map(([place]) => column(place))
  const edge = (side: Side) => <Edge side={side} all={all} size={size} area={() => area.current!.getBoundingClientRect()} onChange={onChange} />
  const nothing = !left!.length && !middle!.length && !right!.length && !bottom!.length
  return (
    <div ref={area} aria-label="Workspace" role="group" className="relative flex min-h-0 flex-1 flex-col overflow-hidden">
      <div className="flex min-h-0 flex-1">
        {left!.length > 0 && <><div className="flex min-h-0 min-w-0 flex-col" style={middle!.length || right!.length ? { width: `${all.left}%` } : { flex: 1 }}>{left}</div>{(middle!.length > 0 || right!.length > 0) && edge("left")}</>}
        {middle!.length > 0 && <div className="flex min-h-0 min-w-0 flex-1 flex-col">{middle}</div>}
        {right!.length > 0 && <>{middle!.length > 0 && edge("right")}<div className="flex min-h-0 min-w-0 flex-col" style={middle!.length ? { width: `${all.right}%` } : { flex: 1 }}>{right}</div></>}
        {nothing && <p className="px-4 py-6 text-sm text-muted">{float!.length ? "" : "Every panel is hidden. Arrange… at the top shows them."}</p>}
      </div>
      {bottom!.length > 0 && <>{edge("bottom")}<div className="flex min-h-0" style={{ height: `${all.bottom}%` }}>{bottom}</div></>}
      {float}
    </div>
  )
}

/** The border of a column. It is pulled, or moved with the arrow keys. */
function Edge({ side, all, area, onChange }: { side: Side; all: Workspace; size: () => { w: number; h: number }; area: () => DOMRect; onChange: (next: Workspace) => void }) {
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

function PanelFrame({ panel: p, all, onChange, size, children }: { panel: Panel; all: Workspace; onChange: (next: Workspace) => void; size: () => { w: number; h: number }; children: ReactNode }) {
  const floats = p.place === "float"
  const held = useRef<{ x: number; y: number } | null>(null)
  const frame = useRef<HTMLElement>(null)
  const name = panelName(p.id)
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
  return (
    <section ref={frame} data-panel={p.id} aria-label={`${name} panel`} tabIndex={-1} onPointerUp={keepSize}
      className={cn("flex min-h-0 min-w-0 flex-col", floats ? "absolute bg-panel z-[4] max-h-full max-w-full overflow-hidden rounded border border-line shadow-lg" : "border-line [&:not(:first-child)]:border-t", !floats && !p.rolled && "flex-1", floats && !p.rolled && "resize")}
      style={floats ? { left: p.x, top: p.y, width: p.w, height: p.rolled ? undefined : p.h } : undefined}>
      <header className="flex shrink-0 items-center gap-1 border-b border-line bg-wash px-2 text-xs">
        <h2 tabIndex={floats ? 0 : undefined} title={floats ? "Pull it, or move it with the arrow keys" : undefined}
          className={cn("min-w-0 flex-1 truncate py-1 font-medium", floats && "cursor-move touch-none select-none")} onKeyDown={nudge}
          onPointerDown={(e) => {
            if (!floats) return
            held.current = { x: e.clientX - p.x, y: e.clientY - p.y }
            e.currentTarget.setPointerCapture(e.pointerId)
          }}
          onPointerMove={(e) => held.current && onChange(moved(all, p.id, e.clientX - held.current.x, e.clientY - held.current.y, size()))}
          onPointerUp={() => { held.current = null }} onPointerCancel={() => { held.current = null }}>{name}</h2>
        <select aria-label={`Place of ${name}`} className="h-6 rounded border border-line bg-panel text-xs" value={p.place} onChange={(e) => onChange(change(all, p.id, { place: e.target.value as Place }))}>
          {PLACES.map(([place, text]) => <option key={place} value={place}>{text}</option>)}
        </select>
        <Button size="sm" variant="ghost" className="h-6 px-1.5 text-xs" aria-expanded={!p.rolled} aria-label={`${p.rolled ? "Open" : "Roll up"} ${name}`} title={p.rolled ? "Open" : "Roll up"} onClick={() => onChange(change(all, p.id, { rolled: !p.rolled }))}>{p.rolled ? "▸" : "▾"}</Button>
        <Button size="sm" variant="ghost" className="h-6 px-1.5 text-xs" aria-label={`Hide ${name}`} title="Hide. Arrange… shows it again" onClick={() => onChange(change(all, p.id, { shown: false }))}>×</Button>
      </header>
      {!p.rolled && <div className="flex min-h-0 flex-1 flex-col overflow-auto">{children}</div>}
    </section>
  )
}

/** Which panels are shown and where, and the buttons at the top. */
export function ArrangePanel({ all, onChange, buttons, onButtons }: { all: Workspace; onChange: (next: Workspace) => void; buttons: Buttons; onButtons: (next: Buttons) => void }) {
  const move = (label: string, step: (by: -1 | 1) => void) => ([-1, 1] as const).map((by) => (
    <Button key={by} size="sm" variant="ghost" className="h-7" aria-label={`Move ${label} ${by < 0 ? "earlier" : "later"}`} onClick={() => step(by)}>{by < 0 ? "↑" : "↓"}</Button>
  ))
  return (
    <div className="flex flex-col gap-4 text-sm">
      <section>
        <label className="flex items-start gap-2">
          <input type="checkbox" role="switch" className="mt-1" aria-checked={all.on} checked={all.on} onChange={(e) => onChange({ ...all, on: e.target.checked })} />
          <span>Several panels at once<span className="block text-xs text-muted">Without it, the log or the map is shown, with the spots beside the log.</span></span>
        </label>
        <ul className="mt-2">
          {all.panels.map((p) => (
            <li key={p.id} className="flex items-center gap-2 border-t border-line py-1">
              <label className="flex min-w-40 items-center gap-2"><input type="checkbox" checked={p.shown} onChange={(e) => onChange(change(all, p.id, { shown: e.target.checked, rolled: false }))} />{panelName(p.id)}</label>
              <select aria-label={`Where ${panelName(p.id)} stands`} className="h-7 rounded border border-line bg-panel" value={p.place} onChange={(e) => onChange(change(all, p.id, { place: e.target.value as Place }))}>
                {PLACES.map(([place, text]) => <option key={place} value={place}>{text}</option>)}
              </select>
              {move(panelName(p.id), (by) => onChange(shift(all, p.id, by)))}
            </li>
          ))}
        </ul>
        <Button size="sm" variant="outline" className="mt-2" onClick={() => onChange({ ...USUAL, on: all.on })}>Panels as they came</Button>
        <p className="mt-1 text-xs text-muted">Pull the border between two parts to change their size. Alt+W goes from panel to panel.</p>
      </section>
      <section>
        <h3 className="font-medium">Buttons at the top</h3>
        <ul className="mt-2">
          {buttons.order.map((id) => {
            const name = BUTTONS.find(([b]) => b === id)![1]
            return (
              <li key={id} className="flex items-center gap-2 border-t border-line py-1">
                <label className="flex min-w-40 items-center gap-2"><input type="checkbox" checked={!buttons.hidden.includes(id)} onChange={(e) => onButtons({ ...buttons, hidden: e.target.checked ? buttons.hidden.filter((h) => h !== id) : [...buttons.hidden, id] })} />{name}</label>
                {move(`the button ${name}`, (by) => onButtons(moveButton(buttons, id, by)))}
              </li>
            )
          })}
        </ul>
        <Button size="sm" variant="outline" className="mt-2" onClick={() => onButtons(USUAL_BUTTONS)}>Buttons as they came</Button>
        <p className="mt-1 text-xs text-muted">Arrange…, Help and Settings always stay.</p>
      </section>
    </div>
  )
}
