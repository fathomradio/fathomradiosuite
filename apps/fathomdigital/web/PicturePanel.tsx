import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react"
import { Button, cn } from "@fathom/ui"

import type { Contact } from "./api.ts"
import { fileText, signalText, type Digital } from "./digital.ts"
import { FIELD } from "./Layer.tsx"
import { toPng } from "./keep.ts"
import { isPlain, PLAIN, retouch, touched, type Touch } from "./retouch.ts"
import { about, isOpen, isWhole, KEEP, nextTo, shotName, utcMinute, type Shot } from "./shots.ts"

/** A picture on a canvas of its own size. Its style says how large it looks. */
function Canvas({ shot, rgba, className, label }: { shot: Shot; rgba: Shot["rgba"]; className: string; label: string }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  useEffect(() => {
    canvas.current?.getContext("2d")?.putImageData(new ImageData(rgba, shot.width, shot.height), 0, 0)
  }, [rgba, shot.width, shot.height, shot.rows])
  return <canvas ref={canvas} width={shot.width} height={shot.height} role="img" aria-label={label} className={className} />
}

/** A contact with the time of the picture, not that of the logging. */
function LogForm({ shot, onLog, onDone }: { shot: Shot; onLog: (contact: Contact) => Promise<void>; onDone: (text: string) => void }) {
  const [call, setCall] = useState(shot.call ?? "")
  const [mhz, setMhz] = useState(shot.dialHz === null ? "" : (shot.dialHz / 1e6).toFixed(3))
  const [why, setWhy] = useState("")
  const hz = Math.round(Number(mhz.replace(",", ".")) * 1e6)
  const send = async () => {
    try {
      await onLog({ call, hz, mode: "SSTV", utcMs: shot.atMs, note: `Picture in ${shot.name}` })
      onDone("Opened in FathomLogger")
    } catch (e) {
      setWhy(`Not opened: ${String(e)}`)
    }
  }
  return (
    <form aria-label="Log this contact" className="flex flex-wrap items-center gap-2 border-t border-line pt-2" onSubmit={(e) => {
      e.preventDefault()
      void send()
    }}>
      <input autoFocus aria-label="Callsign" placeholder="Call" maxLength={20} className={cn(FIELD, "h-7 w-24 font-mono uppercase")} value={call} onChange={(e) => setCall(e.target.value)} />
      <label className="flex items-center gap-1"><input aria-label="Frequency in MHz" inputMode="decimal" maxLength={12} className={cn(FIELD, "h-7 w-24 font-mono")} value={mhz} onChange={(e) => setMhz(e.target.value)} />MHz</label>
      <span>{utcMinute(shot.atMs)} UTC</span>
      <Button type="submit" size="sm" variant="outline" disabled={!call.trim() || !(hz > 0)}>Open in FathomLogger</Button>
      <p role="status" className="basis-full text-muted">{why || "Check it and save it there."}</p>
    </form>
  )
}

/** The digital signal and the file in it. */
function DigitalLine({ digital: { signal, file } }: { digital: Digital }) {
  const share = file && !file.over && file.of ? file.parts / file.of : null
  return (
    <div className="flex flex-col gap-1 text-xs">
      <p role="status" className={signal ? "text-ink" : "text-muted"}>{signal ? signalText(signal) : "No digital signal now"}</p>
      {file && <p>{fileText(file)}</p>}
      {share !== null && <progress aria-label="Parts received" className="h-1.5 w-full" max={1} value={share} />}
      {file?.why && <p className="text-muted">{file.why}</p>}
      {file?.text && <pre className="max-h-40 overflow-auto border border-line p-2 whitespace-pre-wrap">{file.text}</pre>}
    </div>
  )
}

/** The picture that is coming in, or one of the newest that did. */
export function PicturePanel({ shots, digital, onSave, onLog, onDelete, onCards }: {
  /** Oldest first. */
  shots: Shot[]
  /** What is heard in HamDRM, or null for slow-scan. */
  digital: Digital | null
  onSave: (name: string, png: Blob) => void
  /** Open a contact in the logger. Fails with why it could not. */
  onLog: (contact: Contact) => Promise<void>
  onDelete: (key: number) => void
  onCards: () => void
}) {
  /** Null follows the newest. */
  const [picked, setPicked] = useState<number | null>(null)
  const [touches, setTouches] = useState<Touch[]>([PLAIN])
  const touch = touches.at(-1)!
  const [original, setOriginal] = useState(false)
  const [said, setSaid] = useState("")
  const shown = shots.find((s) => s.key === picked) ?? shots.at(-1)
  const key = shown?.key
  const [logging, setLogging] = useState(false)
  useEffect(() => {
    setSaid("")
    setLogging(false)
  }, [key])
  const change = (part: Partial<Touch>) => {
    setOriginal(false)
    setTouches((old) => touched(old, part))
  }
  // A picture that is coming in is shown as it comes: touching it up each time a row is added is too slow for the largest ones.
  const plain = !shown || original || isOpen(shown)
  const rgba = useMemo(() => (!shown ? null : plain ? shown.rgba : retouch(shown.rgba, shown.width, shown.height, shown.rows, touch)), [shown, plain, touch])
  if (!shown || !rgba) {
    return (
      <section aria-label="Pictures" className="flex min-h-0 flex-1 flex-col gap-2 border-line p-4 text-sm text-muted max-[959px]:border-t min-[960px]:w-[440px] min-[960px]:flex-none min-[960px]:border-l">
        {digital && <DigitalLine digital={digital} />}
        <p className="text-ink">No pictures yet.</p>
        {digital ? <p>HamDRM pictures appear here once they are complete. Tune so that the three steady lines are at the Pilot marks on the waterfall. A signal up to 250 Hz off is found too.</p> : <><p>Slow-scan TV (SSTV) pictures appear here while they are received: Martin, Scottie, Robot, PD, Pasokon, SC2, MP, MR, ML and FAX480. Tune so that the sync pulse, the lowest tone, is at the Sync mark on the waterfall. A picture up to 1 kHz off is found too.</p>
        <p>If you missed the beginning, the picture still starts after a few seconds.</p></>}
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
      await navigator.clipboard.write([new ClipboardItem({ "image/png": toPng(rgba, shown.width, shown.height) })])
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
      {digital && <DigitalLine digital={digital} />}
      <Canvas shot={shown} rgba={rgba} label={about(shown)} className="block h-auto w-full bg-black" />
      <p className="flex items-center justify-between gap-2"><span>{about(shown)}</span>{Math.abs(shown.offHz) >= 20 && <span className="shrink-0 text-muted">{Math.round(Math.abs(shown.offHz))} Hz {shown.offHz > 0 ? "high" : "low"}</span>}</p>
      <div className="flex flex-wrap items-center gap-1">
        <Button size="sm" variant="outline" disabled={isOpen(shown)} onClick={() => toPng(rgba, shown.width, shown.height).then((blob) => onSave(shotName(shown), blob), () => setSaid("Could not save"))}>Save…</Button>
        <Button size="sm" variant="ghost" onClick={copy}>Copy</Button>
        <Button size="sm" variant="ghost" disabled={isOpen(shown)} onClick={() => {
          setPicked(null)
          onDelete(shown.key)
        }}>Delete</Button>
        <Button size="sm" variant="ghost" disabled={isOpen(shown) || shown.test} aria-expanded={logging} onClick={() => setLogging((old) => !old)}>Log contact…</Button>
        <Button size="sm" variant="ghost" onClick={onCards}>Send a picture</Button>
        <span role="status" className="text-muted">{said}</span>
        {picked !== null && shots.at(-1) !== shown && <Button size="sm" variant="ghost" className="ml-auto" onClick={() => setPicked(null)}>{isOpen(shots.at(-1)!) ? "Show the picture coming in" : "Show the newest"}</Button>}
      </div>
      {logging && <LogForm key={shown.key} shot={shown} onLog={onLog} onDone={(text) => {
        setLogging(false)
        setSaid(text)
      }} />}
      <div role="toolbar" aria-label="Received pictures" className="grid grid-cols-6 gap-1" onKeyDown={move}>
        {shots.map((s) => (
          <button key={s.key} type="button" data-key={s.key} tabIndex={s === shown ? 0 : -1} aria-pressed={s === shown} aria-label={about(s)} title={about(s)}
            className={cn("relative aspect-[5/4] overflow-hidden rounded-sm border bg-black", s === shown ? "border-amber" : "border-line")} onClick={() => setPicked(s === shots.at(-1) ? null : s.key)}>
            <Canvas shot={s} rgba={s.rgba} label="" className="h-full w-full object-cover" />
            {!isWhole(s) && <span className="absolute inset-x-0 bottom-0 bg-black/70 text-center text-white">{Math.round((100 * s.rows) / s.height)}%</span>}
          </button>
        ))}
      </div>
      <fieldset disabled={isOpen(shown)} className="flex flex-col gap-1 border-t border-line pt-2 disabled:opacity-50">
        <legend className="sr-only">Adjust</legend>
        {slide("Lightness", touch.light, 100, (light) => change({ light }))}
        {slide("Contrast", touch.contrast, 100, (contrast) => change({ contrast }))}
        {slide("Sharpness", touch.sharp, 2, (sharp) => change({ sharp }))}
        <div className="flex flex-wrap gap-x-4 gap-y-1">
          {tick("Automatic contrast", touch.auto, (auto) => change({ auto, equal: false }))}
          {tick("Equalize", touch.equal, (equal) => change({ equal, auto: false }))}
          {tick("Remove specks", touch.noise, (noise) => change({ noise }))}
          {tick("Invert", touch.invert, (invert) => change({ invert }))}
        </div>
        {(touches.length > 1 || !isPlain(touch)) && (
          <div className="flex flex-wrap items-center gap-2">
            <Button size="sm" variant="ghost" disabled={touches.length < 2} onClick={() => {
              setOriginal(false)
              setTouches((old) => old.slice(0, -1))
            }}>Undo</Button>
            <button type="button" aria-pressed={original} disabled={isPlain(touch)} className={cn(FIELD, "h-7")} onClick={() => setOriginal((old) => !old)}>{original ? "Showing the original" : "Show the original"}</button>
            <Button size="sm" variant="ghost" disabled={isPlain(touch)} onClick={() => change(PLAIN)}>Reset</Button>
            <span className="text-muted">Save and Copy use the adjusted picture.</span>
          </div>
        )}
      </fieldset>
    </section>
  )
}
