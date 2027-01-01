import { useId, type ReactNode } from "react"

import { CELL_LABELS } from "./cells.ts"
import { DASH_LABELS, DEFAULT_DISPLAY, LINE_LABELS, NIGHT_LABELS, RINGS_KM, SPACINGS_DEG, type LineDash, type LineKind, type MapDisplay, type NightFrom } from "./display.ts"
import { overlay } from "./overlays.ts"
import { BANDS, MODE_LABELS, type ModeKind, type PinColoring } from "./pins.ts"
import { formatDistance } from "./stations.ts"

export interface DisplayPanelProps {
  display: MapDisplay
  /** Each change is shown on the map at once. Store it to keep it. */
  onChange: (display: MapDisplay) => void
  /** Rings and range need a home. */
  home?: boolean
  /** Overlays the app draws, by ID, whose color can be chosen. */
  layers?: Readonly<Record<string, string>>
  distanceUnit?: "km" | "mi"
  className?: string
}

/** The theme's colour as `#rrggbb`, for a colour field that has no choice of its own yet. */
function shown(color: string): string {
  if (/^#[0-9a-f]{6}$/i.test(color)) return color
  const probe = document.createElement("canvas").getContext("2d")
  const name = /^var\((--[\w-]+)\)$/.exec(color)?.[1] ?? (color === "currentColor" ? "--color-foam" : undefined)
  if (!probe || !name) return "#888888"
  probe.fillStyle = "#888888"
  probe.fillStyle = getComputedStyle(document.documentElement).getPropertyValue(name).trim() || "#888888"
  // Painted and read back, since a theme may name its colours in other ways.
  probe.fillRect(0, 0, 1, 1)
  const [r, g, b] = probe.getImageData(0, 0, 1, 1).data
  return `#${[r, g, b].map((v) => v!.toString(16).padStart(2, "0")).join("")}`
}

const NIGHTS = [1, 2, 3, 4] as const

/**
 * What the map draws and in which colours: each kind of line, night shading,
 * grid labels, sun, moon and grid cells. It changes only the drawing.
 */
export function DisplayPanel({ display, onChange, home = false, layers = {}, distanceUnit = "km", className }: DisplayPanelProps) {
  const id = useId()
  const box = "bg-transparent border border-line rounded px-1 py-0.5"
  const set = (part: Partial<MapDisplay>) => onChange({ ...display, ...part })
  const check = (name: string, on: boolean, change: (on: boolean) => void, note?: string) => (
    <label className="flex items-center gap-2">
      <input type="checkbox" checked={on} onChange={(e) => change(e.currentTarget.checked)} />
      {name}
      {note ? <span className="text-xs text-muted">{note}</span> : null}
    </label>
  )
  const slider = (name: string, value: number, change: (value: number) => void, max = 1, step = 0.05) => (
    <input type="range" aria-label={name} title={name} className="w-20" min={0} max={max} step={step} value={value} onChange={(e) => change(Number(e.currentTarget.value))} />
  )
  const swatch = (name: string, value: string, change: (value: string) => void) => (
    <input type="color" aria-label={name} title={name} className="h-6 w-8 bg-transparent" value={shown(value)} onChange={(e) => change(e.currentTarget.value)} />
  )
  const line = (kind: LineKind, extra?: ReactNode) => {
    const style = display.lines[kind]
    const change = (part: Partial<typeof style>) => set({ lines: { ...display.lines, [kind]: { ...style, ...part } } })
    const name = LINE_LABELS[kind]
    return (
      <div key={kind} className="flex flex-wrap items-center gap-2">
        <span className="min-w-36 flex-1">{check(name, style.on, (on) => change({ on }), kind === "rings" && !home ? "Set your grid square first" : undefined)}</span>
        {style.on ? (
          <>
            {extra}
            {style.dash ? (
              <>
                <select aria-label={`${name}: line`} className={box} value={style.dash} onChange={(e) => change({ dash: e.currentTarget.value as LineDash })}>
                  {(Object.keys(DASH_LABELS) as LineDash[]).map((dash) => <option key={dash} value={dash}>{DASH_LABELS[dash]}</option>)}
                </select>
                {check("Moving", !!style.moving, (moving) => change({ moving }))}
              </>
            ) : null}
            {swatch(`${name}: color`, style.color, (color) => change({ color }))}
            {slider(`${name}: strength`, style.opacity, (opacity) => change({ opacity }))}
            {slider(`${name}: width`, style.width, (width) => change({ width: Math.max(0.2, width) }), 5, 0.2)}
          </>
        ) : null}
      </div>
    )
  }
  const cells = (part: Partial<MapDisplay["cells"]>) => set({ cells: { ...display.cells, ...part } })
  const pins = (part: Partial<MapDisplay["pins"]>) => set({ pins: { ...display.pins, ...part } })
  const night = (part: Partial<MapDisplay["night"]>) => set({ night: { ...display.night, ...part } })
  return (
    <div className={["flex flex-col gap-3 text-sm", className].filter(Boolean).join(" ")}>
      <fieldset className="flex flex-col gap-1">
        <legend className="font-semibold">Lines</legend>
        {line("coast")}
        {line("countries")}
        {line("states")}
        {line("zones")}
        {line("meridians", (
          <select aria-label="Degrees between lines" className={box} value={display.spacingDeg} onChange={(e) => set({ spacingDeg: Number(e.currentTarget.value) })}>
            {SPACINGS_DEG.map((d) => <option key={d} value={d}>{d}°</option>)}
          </select>
        ))}
        {line("parallels")}
        {line("grid")}
        {line("rings", (
          <select aria-label="Distance between rings" className={box} value={display.ringsKm} onChange={(e) => set({ ringsKm: Number(e.currentTarget.value) })}>
            {RINGS_KM.map((km) => <option key={km} value={km}>{formatDistance(km, distanceUnit)}</option>)}
          </select>
        ))}
        {line("path")}
        {line("own")}
        {line("others")}
        {line("heard")}
        {check("Label grid squares", display.gridLabels, (gridLabels) => set({ gridLabels }))}
      </fieldset>
      <fieldset className="flex flex-col gap-1">
        <legend className="font-semibold">Stations</legend>
        <label className="flex items-center gap-2">
          Color by
          <select className={box} value={display.pins.color} onChange={(e) => pins({ color: e.currentTarget.value as PinColoring })}>
            <option value="layer">Station type</option>
            <option value="band">Band</option>
            <option value="mode">Mode</option>
          </select>
        </label>
        <div className="grid grid-cols-3 gap-1">
          {display.pins.color === "band"
            ? BANDS.map(([name]) => (
                <span key={name} className="flex items-center gap-1">
                  {swatch(`Stations on ${name}`, display.pins.bands[name], (color) => pins({ bands: { ...display.pins.bands, [name]: color } }))}
                  {name}
                </span>
              ))
            : display.pins.color === "mode"
              ? (Object.keys(MODE_LABELS) as ModeKind[]).map((kind) => (
                  <span key={kind} className="flex items-center gap-1">
                    {swatch(`Stations in ${MODE_LABELS[kind]}`, display.pins.modes[kind], (color) => pins({ modes: { ...display.pins.modes, [kind]: color } }))}
                    {MODE_LABELS[kind]}
                  </span>
                ))
              : Object.entries(layers).map(([id, name]) => (
                  <span key={id} className="flex items-center gap-1">
                    {swatch(`${name}: color`, display.pins.layers[id] ?? overlay(id)?.color ?? "currentColor", (color) => pins({ layers: { ...display.pins.layers, [id]: color } }))}
                    {name}
                  </span>
                ))}
        </div>
        {check("Outline the grid square of each station", display.pins.squares, (squares) => pins({ squares }))}
      </fieldset>
      <fieldset className="flex flex-col gap-1">
        <legend className="font-semibold">Sky</legend>
        <div className="flex flex-wrap items-center gap-2">
          <span className="min-w-36 flex-1">{check("Night", display.night.on, (on) => night({ on }))}</span>
          {display.night.on ? (
            <>
              <select aria-label="Night begins at" className={box} value={display.night.from} onChange={(e) => night({ from: Number(e.currentTarget.value) as NightFrom })}>
                {NIGHTS.map((from) => <option key={from} value={from}>{NIGHT_LABELS[from]}</option>)}
              </select>
              {slider("Night: strength", display.night.opacity, (opacity) => night({ opacity }))}
            </>
          ) : null}
        </div>
        {check("Point where the sun is overhead", display.sun, (sun) => set({ sun }))}
        {check("Point where the moon is overhead", display.moon, (moon) => set({ moon }))}
      </fieldset>
      <fieldset className="flex flex-col gap-1">
        <legend className="font-semibold">Grid cells</legend>
        {check("Color grid squares with stations", display.cells.on, (on) => cells({ on }))}
        {display.cells.on ? (
          <>
            <div className="flex flex-wrap items-center gap-2">
              <select aria-label="Cells show" className={box} value={display.cells.mode} onChange={(e) => cells({ mode: e.currentTarget.value as MapDisplay["cells"]["mode"] })}>
                <option value="combined">Log and live</option>
                <option value="log">Log only</option>
                <option value="live">Live only</option>
              </select>
              <select aria-label="Cell size" className={box} value={display.cells.precision} onChange={(e) => cells({ precision: Number(e.currentTarget.value) as MapDisplay["cells"]["precision"] })}>
                <option value={2}>Fields, FN</option>
                <option value={4}>Squares, FN31</option>
                <option value={6}>Subsquares, FN31pr</option>
              </select>
              {slider("Cells: strength", display.cells.fillOpacity, (fillOpacity) => cells({ fillOpacity }))}
            </div>
            <label htmlFor={`${id}-min`}>
              Live fades out after{" "}
              <input id={`${id}-min`} type="number" min={1} max={1440} className={`${box} w-16 tabular-nums`} value={display.cells.minutes} onChange={(e) => cells({ minutes: Math.min(1440, Math.max(1, Math.round(Number(e.currentTarget.value)) || 1)) })} />{" "}
              min
            </label>
            <div className="grid grid-cols-2 gap-1">
              {(Object.keys(CELL_LABELS) as (keyof typeof CELL_LABELS)[]).map((kind) => (
                <span key={kind} className="flex items-center gap-2">
                  {swatch(`Cells: ${CELL_LABELS[kind]}`, display.cells.colors[kind], (color) => cells({ colors: { ...display.cells.colors, [kind]: color } }))}
                  {CELL_LABELS[kind]}
                </span>
              ))}
            </div>
          </>
        ) : null}
      </fieldset>
      <button type="button" className="min-h-6 self-start rounded px-1 text-xs underline hover:bg-wash" onClick={() => onChange(DEFAULT_DISPLAY)}>
        Reset map display
      </button>
    </div>
  )
}
