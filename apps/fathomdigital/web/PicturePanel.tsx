import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react"
import { Button, cn } from "@fathom/ui"

import { FIELD } from "./Layer.tsx"
import { isPlain, PLAIN, retouch, type Touch } from "./retouch.ts"
import { about, isOpen, isWhole, KEEP, nextTo, shotName, type Shot } from "./shots.ts"

/** A picture on a canvas of its own size. Its style says how large it looks. */
function Canvas({ shot, rgba, className, label }: { shot: Shot; rgba: Shot["rgba"]; className: string; label: string }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  useEffect(() => {
    canvas.current?.getContext("2d")?.putImageData(new ImageData(rgba, shot.width, shot.height), 0, 0)
  }, [rgba, shot.width, shot.height, shot.rows])
  return <canvas ref={canvas} width={shot.width} height={shot.height} role="img" aria-label={label} className={className} />
}

async function png(shot: Shot, rgba: Shot["rgba"]): Promise<Blob> {
  const canvas = document.createElement("canvas")
  canvas.width = shot.width
  canvas.height = shot.height
  canvas.getContext("2d")!.putImageData(new ImageData(rgba, shot.width, shot.height), 0, 0)
  return new Promise((done, fail) => canvas.toBlob((blob) => (blob ? done(blob) : fail(Error("The picture could not be made"))), "image/png"))
}

/** The picture that is coming in, or one of the newest that did. */
export function PicturePanel({ shots, onSave, onDelete, onCards }: {
  /** Oldest first. */
  shots: Shot[]
  onSave: (name: string, png: Blob) => void
  onDelete: (key: number) => void
  onCards: () => void
}) {
  /** Null follows the newest. */
  const [picked, setPicked] = useState<number | null>(null)
  const [touch, setTouch] = useState<Touch>(PLAIN)
  const [original, setOriginal] = useState(false)
  const [said, setSaid] = useState("")
  const shown = shots.find((s) => s.key === picked) ?? shots.at(-1)
  const key = shown?.key
  useEffect(() => setSaid(""), [key])
  const change = (part: Partial<Touch>) => {
    setOriginal(false)
    setTouch((old) => ({ ...old, ...part }))
  }
  // A picture that is coming in is shown as it comes: touching it up each time a row is added is too slow for the largest ones.
  const plain = !shown || original || isOpen(shown)
  const rgba = useMemo(() => (!shown ? null : plain ? shown.rgba : retouch(shown.rgba, shown.width, shown.height, shown.rows, touch)), [shown, plain, touch])
  if (!shown || !rgba) {
    return (
      <section aria-label="Pictures" className="flex min-h-0 flex-1 flex-col gap-2 border-line p-4 text-sm text-muted max-[959px]:border-t min-[960px]:w-[440px] min-[960px]:flex-none min-[960px]:border-l">
        <p className="text-ink">No pictures yet.</p>
        <p>Any slow-scan picture shows here as it comes: Martin, Scottie, Robot, PD, Pasokon and SC2-180. Tune so that the lowest tone, the sync pulse, is at the first mark on the waterfall. A picture up to 1 kHz off is found too.</p>
        <p>One whose beginning you missed is found after a few seconds.</p>
        <Button size="sm" variant="outline" className="self-start" onClick={onCards}>Send a picture</Button>
      </section>
    )
  }
  const move = (e: KeyboardEvent) => {
    const step = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1, Home: -KEEP, End: KEEP }[e.key]
    if (step === undefined) return
    e.preventDefault()
    const to = nextTo(shots, shown.key, step)
    setPicked(to === shots.at(-1)!.key ? null : to)
    e.currentTarget.querySelector<HTMLButtonElement>(`[data-key="${to}"]`)?.focus()
  }
  const copy = async () => {
    try {
      await navigator.clipboard.write([new ClipboardItem({ "image/png": png(shown, rgba) })])
      setSaid("Copied")
    } catch {
      setSaid("Could not copy")
    }
  }
  const slide = (name: string, value: number, most: number, set: (v: number) => void) => (
    <label className="flex items-center gap-2">
      <span className="w-20">{name}</span>
      <input type="range" aria-label={name} min={-most} max={most} value={value} className="min-w-0 flex-1" onChange={(e) => set(Number(e.target.value))} />
      <span className="w-8 text-right font-mono">{value}</span>
    </label>
  )
  const tick = (name: string, value: boolean, set: (v: boolean) => void) => (
    <label className="flex items-center gap-1"><input type="checkbox" checked={value} onChange={(e) => set(e.target.checked)} />{name}</label>
  )
  return (
    <section aria-label="Pictures" className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto border-line p-2 text-xs max-[959px]:border-t min-[960px]:w-[440px] min-[960px]:flex-none min-[960px]:border-l">
      <Canvas shot={shown} rgba={rgba} label={about(shown)} className="block h-auto w-full bg-black" />
      <p className="flex items-center justify-between gap-2"><span>{about(shown)}</span>{Math.abs(shown.offHz) >= 20 && <span className="shrink-0 text-muted">{Math.round(Math.abs(shown.offHz))} Hz {shown.offHz > 0 ? "high" : "low"}</span>}</p>
      <div className="flex flex-wrap items-center gap-1">
        <Button size="sm" variant="outline" disabled={isOpen(shown)} onClick={() => png(shown, rgba).then((blob) => onSave(shotName(shown), blob), () => setSaid("Could not save"))}>Save…</Button>
        <Button size="sm" variant="ghost" onClick={copy}>Copy</Button>
        <Button size="sm" variant="ghost" disabled={isOpen(shown)} onClick={() => {
          setPicked(null)
          onDelete(shown.key)
        }}>Delete</Button>
        <Button size="sm" variant="ghost" onClick={onCards}>Send a picture</Button>
        <span role="status" className="text-muted">{said}</span>
        {picked !== null && shots.at(-1) !== shown && <Button size="sm" variant="ghost" className="ml-auto" onClick={() => setPicked(null)}>{isOpen(shots.at(-1)!) ? "Show the one coming in" : "Show the newest"}</Button>}
      </div>
      <div role="toolbar" aria-label="Pictures kept" className="grid grid-cols-6 gap-1" onKeyDown={move}>
        {shots.map((s) => (
          <button key={s.key} type="button" data-key={s.key} tabIndex={s === shown ? 0 : -1} aria-pressed={s === shown} aria-label={about(s)} title={about(s)}
            className={cn("relative aspect-[5/4] overflow-hidden rounded-sm border bg-black", s === shown ? "border-amber" : "border-line")} onClick={() => setPicked(s === shots.at(-1) ? null : s.key)}>
            <Canvas shot={s} rgba={s.rgba} label="" className="h-full w-full object-cover" />
            {!isWhole(s) && <span className="absolute inset-x-0 bottom-0 bg-black/70 text-center text-white">{Math.round((100 * s.rows) / s.height)}%</span>}
          </button>
        ))}
      </div>
      <fieldset disabled={isOpen(shown)} className="flex flex-col gap-1 border-t border-line pt-2 disabled:opacity-50">
        <legend className="sr-only">Look</legend>
        {slide("Lightness", touch.light, 100, (light) => change({ light }))}
        {slide("Contrast", touch.contrast, 100, (contrast) => change({ contrast }))}
        {slide("Sharpness", touch.sharp, 2, (sharp) => change({ sharp }))}
        <div className="flex flex-wrap gap-x-4 gap-y-1">
          {tick("Automatic contrast", touch.auto, (auto) => change({ auto, equal: false }))}
          {tick("Equalize", touch.equal, (equal) => change({ equal, auto: false }))}
          {tick("Remove specks", touch.noise, (noise) => change({ noise }))}
          {tick("Invert", touch.invert, (invert) => change({ invert }))}
        </div>
        {!isPlain(touch) && (
          <div className="flex items-center gap-2">
            <button type="button" aria-pressed={original} className={cn(FIELD, "h-7")} onClick={() => setOriginal((old) => !old)}>{original ? "Showing the original" : "Show the original"}</button>
            <Button size="sm" variant="ghost" onClick={() => setTouch(PLAIN)}>Reset</Button>
            <span className="text-muted">Save and Copy take what is shown.</span>
          </div>
        )}
      </fieldset>
    </section>
  )
}
