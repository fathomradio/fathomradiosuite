import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react"
import { Button, cn } from "@fathom/ui"

import { about, AS_IT_CAME, chartName, fitted, isAsItCame, isOpen, KEEP, toRgba, type Chart, type Fit, type Image } from "./charts.ts"
import { FIELD } from "./Layer.tsx"
import { toPng } from "./keep.ts"
import { nextTo } from "./shots.ts"

function draw(canvas: HTMLCanvasElement, image: Image) {
  // A new size empties it, so an unchanged one is not set again.
  if (canvas.width !== image.width) canvas.width = image.width
  if (canvas.height !== image.height) canvas.height = image.height
  if (image.width && image.height) canvas.getContext("2d")!.putImageData(new ImageData(toRgba(image.gray), image.width, image.height), 0, 0)
}

/** Every fourth point of every fourth row is enough for a small picture. */
function small(c: Chart): Image {
  const [width, height] = [Math.floor(c.width / 4), Math.floor(c.rows / 4)]
  const gray = new Uint8Array(width * height)
  for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) gray[y * width + x] = c.gray[4 * (y * c.width + x)]!
  return { width, height, gray }
}

function Small({ chart }: { chart: Chart }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  // A chart that is coming in is drawn again every 40 rows.
  const step = isOpen(chart) ? Math.floor(chart.rows / 40) : -chart.rows
  useEffect(() => draw(canvas.current!, small(chart)), [chart.key, step])
  return <canvas ref={canvas} aria-hidden className="h-full w-full object-cover object-top" />
}

const png = (image: Image) => toPng(toRgba(image.gray), image.width, image.height)

/** Prints the chart alone, with one line about it. */
function print(image: Image, text: string) {
  const sheet = document.createElement("div")
  sheet.className = "fathom-sheet"
  const style = document.createElement("style")
  style.textContent = ".fathom-sheet{display:none}@media print{body>*:not(.fathom-sheet){display:none!important}body{background:#fff!important;color:#000!important}.fathom-sheet{display:block}.fathom-sheet canvas{max-width:100%;max-height:92vh}}"
  const canvas = document.createElement("canvas")
  draw(canvas, image)
  const line = document.createElement("p")
  line.textContent = text
  sheet.append(style, canvas, line)
  document.body.append(sheet)
  window.addEventListener("afterprint", () => sheet.remove(), { once: true })
  window.print()
}

/** The chart that is coming in, or one of the newest that did. */
export function ChartPanel({ charts, waiting, live, plan, crop, onCrop, onOrder, onFit, onSave, onDelete }: {
  /** Oldest first. */
  charts: Chart[]
  /** The control signals before a chart are heard. */
  waiting: boolean
  /** Audio arrives, so one can be started. */
  live: boolean
  /** The charts to come, shown instead of these when `open`. It stays, so that it goes on. */
  plan: (open: boolean) => ReactNode
  /** Cut the empty edges off each new chart. */
  crop: boolean
  onCrop: (on: boolean) => void
  /** Start a chart that is being sent already, or end the one under way. */
  onOrder: (start: { ioc: number; lpm: number } | null) => void
  onFit: (key: number, fit: Fit) => void
  onSave: (name: string, png: Blob) => void
  onDelete: (key: number) => void
}) {
  /** Null follows the newest. */
  const [picked, setPicked] = useState<number | null>(null)
  const [large, setLarge] = useState(false)
  const [planning, setPlanning] = useState(false)
  const [said, setSaid] = useState("")
  const [kind, setKind] = useState("120/576")
  const shown = charts.find((c) => c.key === picked) ?? charts.at(-1)
  const newest = charts.at(-1)
  const coming = !!newest && isOpen(newest)
  const canvas = useRef<HTMLCanvasElement>(null)
  const view = useRef<HTMLDivElement>(null)
  const key = shown?.key
  useEffect(() => setSaid(""), [key])
  // Eight rows at a time are smooth enough, and a long chart is large.
  const step = shown && isOpen(shown) ? Math.floor(shown.rows / 8) : -1
  const image = useMemo(() => shown && fitted(shown), [key, step, shown?.fit, shown?.chart])
  useEffect(() => {
    if (canvas.current && image) draw(canvas.current, image)
    // Its newest rows stay in sight.
    if (step >= 0 && view.current) view.current.scrollTop = view.current.scrollHeight
  }, [image, step])
  const controls = (
    <div className="flex flex-wrap items-center gap-1 text-xs">
      {coming ? (
        <Button size="sm" variant="outline" onClick={() => onOrder(null)}>End the chart</Button>
      ) : (
        <>
          <Button size="sm" variant="outline" disabled={!live} title="For a chart whose beginning you missed" onClick={() => {
            const [lpm, ioc] = kind.split("/").map(Number)
            onOrder({ lpm: lpm!, ioc: ioc! })
          }}>Start now</Button>
          <select aria-label="Lines a minute and index of cooperation" className={FIELD} value={kind} onChange={(e) => setKind(e.target.value)}>
            {[576, 288].flatMap((ioc) => [60, 90, 120, 240].map((lpm) => <option key={`${lpm}/${ioc}`} value={`${lpm}/${ioc}`}>{lpm} lines, IOC {ioc}</option>))}
          </select>
        </>
      )}
      <span role="status" className="text-muted">{coming ? "A chart is coming in" : waiting ? "A chart is about to begin" : live ? "Waiting for a chart" : "Receive is off"}</span>
      <Button size="sm" variant="ghost" className="ml-auto" aria-expanded={planning} onClick={() => setPlanning((old) => !old)}>{planning ? "Back to the charts" : "Schedule"}</Button>
    </div>
  )
  const frame = "flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto border-line p-2 text-xs max-[959px]:border-t min-[960px]:flex-none min-[960px]:border-l"
  if (planning || !shown || !image) {
    return (
      <section aria-label="Weather charts" className={cn(frame, "min-[960px]:w-[480px]")}>
        {controls}
        {plan(planning)}
        {!planning && (
          <>
            <p className="text-sm">No charts yet.</p>
            <p className="text-sm text-muted">A chart starts by itself at its start tone or phasing lines. Tune in upper sideband 1.9 kHz below the published frequency, so that black is at 1500 Hz and white at 2300 Hz.</p>
          </>
        )}
      </section>
    )
  }
  const move = (e: KeyboardEvent) => {
    const by = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1, Home: -KEEP, End: KEEP }[e.key]
    if (by === undefined) return
    e.preventDefault()
    const to = nextTo(charts, shown.key, by)
    setPicked(to === newest!.key ? null : to)
    e.currentTarget.querySelector<HTMLButtonElement>(`[data-key="${to}"]`)?.focus()
  }
  const copy = async () => {
    try {
      await navigator.clipboard.write([new ClipboardItem({ "image/png": png(fitted(shown)) })])
      setSaid("Copied")
    } catch {
      setSaid("Could not copy")
    }
  }
  const fit = (part: Partial<Fit>) => onFit(shown.key, { ...shown.fit, ...part })
  const slide = (name: string, value: number, low: number, high: number, set: (v: number) => void) => (
    <label className="flex items-center gap-2">
      <span className="w-16">{name}</span>
      <input type="range" aria-label={name} min={low} max={high} value={value} className="min-w-0 flex-1" onChange={(e) => set(Number(e.target.value))} />
      <span className="w-10 text-right font-mono">{value}</span>
    </label>
  )
  return (
    <section aria-label="Weather charts" className={cn(frame, large ? "min-[960px]:w-[70%]" : "min-[960px]:w-[480px]")}>
      {controls}
      {plan(false)}
      <div ref={view} tabIndex={0} aria-label="Chart" className="min-h-60 flex-1 overflow-auto border border-line bg-black">
        <canvas ref={canvas} role="img" aria-label={about(shown)} className={cn("block", large ? "max-w-none" : "h-auto w-full")} />
      </div>
      <p>{about(shown)}{!shown.phased && isAsItCame(shown.fit) ? " · set its left edge below" : ""}</p>
      <div className="flex flex-wrap items-center gap-1">
        <Button size="sm" variant="ghost" onClick={() => setLarge((old) => !old)}>{large ? "Fit the width" : "Full size"}</Button>
        <Button size="sm" variant="outline" disabled={isOpen(shown)} onClick={() => png(fitted(shown)).then((blob) => onSave(chartName(shown), blob), () => setSaid("Could not save"))}>Save…</Button>
        <Button size="sm" variant="ghost" onClick={copy}>Copy</Button>
        <Button size="sm" variant="ghost" disabled={isOpen(shown)} onClick={() => print(fitted(shown), about(shown))}>Print…</Button>
        <Button size="sm" variant="ghost" disabled={isOpen(shown)} onClick={() => {
          setPicked(null)
          onDelete(shown.key)
        }}>Delete</Button>
        <span role="status" className="text-muted">{said}</span>
        {shown !== newest && <Button size="sm" variant="ghost" className="ml-auto" onClick={() => setPicked(null)}>{coming ? "Show the one coming in" : "Show the newest"}</Button>}
      </div>
      <fieldset className="flex flex-col gap-1">
        <legend className="sr-only">Put it straight</legend>
        {slide("Left edge", shown.fit.shift, 0, shown.width - 1, (shift) => fit({ shift }))}
        {slide("Slant", shown.fit.slant, -Math.floor(shown.width / 4), Math.floor(shown.width / 4), (slant) => fit({ slant }))}
        <div className="flex items-center gap-2">
          <label className="flex items-center gap-1"><input type="checkbox" checked={shown.fit.crop} onChange={(e) => fit({ crop: e.target.checked })} />Cut off empty edges</label>
          <label className="flex items-center gap-1" title="The chart that came is kept"><input type="checkbox" checked={crop} onChange={(e) => onCrop(e.target.checked)} />of each new chart</label>
          {!isAsItCame(shown.fit) && <Button size="sm" variant="ghost" onClick={() => onFit(shown.key, AS_IT_CAME)}>Reset chart alignment</Button>}
        </div>
      </fieldset>
      <div role="toolbar" aria-label="Charts kept" className="grid shrink-0 grid-cols-6 gap-1" onKeyDown={move}>
        {charts.map((c) => (
          <button key={c.key} type="button" data-key={c.key} tabIndex={c === shown ? 0 : -1} aria-pressed={c === shown} aria-label={about(c)} title={about(c)}
            className={cn("aspect-[5/3] overflow-hidden rounded-sm border bg-black", c === shown ? "border-amber" : "border-line")} onClick={() => setPicked(c === newest ? null : c.key)}>
            <Small chart={c} />
          </button>
        ))}
      </div>
    </section>
  )
}
