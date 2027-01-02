import { useCallback, useEffect, useMemo, useRef, useState, type PointerEvent } from "react"
import { Button, cn } from "@fathom/ui"

import type { Backend, Macros } from "./api.ts"
import { addLayer, backRect, fill, filled, FONTS, formatOf, FORMATS, knownFields, LARGEST_FILE, MOST_CARDS, MOST_LAYERS, parseCards, readCards, reorder, rgbText, saveCards, STAGES, wordsOf, writeCards, type Card, type Fields, type Format, type Layer, type NewLayer, type Stage } from "./cards.ts"
import { DIGITAL_FORMATS, parcelName, POINTS, ROBUSTNESS, SPARE, type Parcel } from "./digital.ts"
import { toBase64 } from "./keep.ts"
import type { Progress } from "./Composer.tsx"
import { FIELD } from "./Layer.tsx"
import { PowerLine } from "./PowerLine.tsx"
import { isWhole, type Shot } from "./shots.ts"

/** Images are made smaller than this before they are kept. */
const LARGEST = 1600

const bitmaps = new WeakMap<Blob, Promise<ImageBitmap | null>>()
const bitmapOf = (blob: Blob) => {
  let made = bitmaps.get(blob)
  if (!made) bitmaps.set(blob, (made = createImageBitmap(blob).catch(() => null)))
  return made
}

function canvasOf(width: number, height: number) {
  const canvas = document.createElement("canvas")
  canvas.width = width
  canvas.height = height
  return canvas
}

async function shrink(file: Blob): Promise<Blob> {
  const image = await createImageBitmap(file)
  const by = Math.min(1, LARGEST / Math.max(image.width, image.height))
  const canvas = canvasOf(Math.max(1, Math.round(image.width * by)), Math.max(1, Math.round(image.height * by)))
  canvas.getContext("2d")!.drawImage(image, 0, 0, canvas.width, canvas.height)
  return new Promise((done, fail) => canvas.toBlob((blob) => (blob ? done(blob) : fail(Error("no image"))), "image/png"))
}

/** Paint a card in the size of a format. */
async function paint(card: Card, format: Format, fields: Fields, received: Shot | undefined, editing: boolean): Promise<HTMLCanvasElement> {
  const [, w, h] = formatOf(format)
  // Everything is loaded first, so that nothing is drawn out of order.
  const back = card.back.image && (await bitmapOf(card.back.image))
  const images = new Map<number, CanvasImageSource & { width: number; height: number }>()
  for (const l of card.layers) {
    if (l.kind !== "image") continue
    if (l.image) {
      const image = await bitmapOf(l.image)
      if (image) images.set(l.id, image)
    } else if (received) {
      const canvas = canvasOf(received.width, received.height)
      canvas.getContext("2d")!.putImageData(new ImageData(received.rgba, received.width, received.height), 0, 0)
      images.set(l.id, canvas)
    }
  }
  const canvas = canvasOf(w, h)
  const g = canvas.getContext("2d", { willReadFrequently: true })!
  g.fillStyle = card.back.color
  g.fillRect(0, 0, w, h)
  if (back) {
    const r = backRect(back.width, back.height, w, h, card.back)
    g.drawImage(back, r.x, r.y, r.w, r.h)
  }
  for (const l of card.layers) {
    if (l.kind === "image") {
      const image = images.get(l.id)
      const [ih, ratio] = [l.size * h, image ? image.width / image.height : 1.25]
      const [x, y] = [l.x * w - (ih * ratio) / 2, l.y * h - ih / 2]
      if (image) g.drawImage(image, x, y, ih * ratio, ih)
      else if (editing) {
        g.strokeStyle = "#ffffff"
        g.setLineDash([4, 4])
        g.strokeRect(x, y, ih * ratio, ih)
        g.setLineDash([])
      }
      continue
    }
    const lines = fill(l.text, fields, editing).split("\n")
    const px = l.size * h
    g.font = `${l.bold ? "bold " : ""}${px}px ${FONTS[l.font]}`
    g.textAlign = l.align
    g.textBaseline = "middle"
    g.lineJoin = "round"
    lines.forEach((line, n) => {
      const y = l.y * h + (n - (lines.length - 1) / 2) * px * 1.15
      if (l.outline) {
        g.strokeStyle = l.outline
        g.lineWidth = Math.max(2, px / 7)
        g.strokeText(line, l.x * w, y)
      }
      g.fillStyle = l.color
      g.fillText(line, l.x * w, y)
    })
  }
  return canvas
}

const CONTACT = [["call", "Call"], ["report", "Report"], ["grid", "Grid"], ["name", "Name"], ["place", "Location"]] as const

/** Write a card and send it as a slow-scan or digital picture. Send is pressed for each one. */
export function CardPanel({ backend, digital, shots, dialHz, whyNot, onSend, onTune, progress, now, onBack }: {
  backend: Pick<Backend, "macros" | "lookUp" | "radioPower" | "rehearse" | "stopSending" | "pickSave" | "saveText" | "parcelSeconds">
  /** Send HamDRM, not slow-scan. */
  digital: boolean
  /** Oldest first. */
  shots: Shot[]
  dialHz: number | null
  /** Why a transmission of so many seconds cannot be sent now, or null. */
  whyNot: (seconds: number) => string | null
  /** With how to send it, `picture` is a JPEG file. Otherwise it is red, green and blue. */
  onSend: (format: Format, picture: string, words: string, parcel?: Parcel) => void
  onTune: () => void
  progress: Progress
  now: number
  onBack: () => void
}) {
  const [cards, setCards] = useState<Card[] | null>(null)
  const [key, setKey] = useState(1)
  const [picked, setPicked] = useState<number | "back">("back")
  const [format, setFormat] = useState<Format>(digital ? "hamdrm-320" : "martin-1")
  const [form, setForm] = useState<Pick<Parcel, "robustness" | "points" | "spare">>({ robustness: "b", points: 16, spare: 0 })
  const [quality, setQuality] = useState(0.5)
  /** Bytes and seconds of the digital picture as it is now. */
  const [load, setLoad] = useState<{ bytes: number; seconds: number } | null>(null)
  const [mine, setMine] = useState<Macros["station"]>({})
  const [contact, setContact] = useState<Fields>({})
  const latest = useRef(contact)
  latest.current = contact
  const [clean, setClean] = useState(false)
  const [looking, setLooking] = useState(false)
  const lookUp = () => {
    setLooking(true)
    backend.lookUp(contact.call!.trim().toUpperCase()).then((known) => {
      // The operator may have typed meanwhile.
      const next = filled(latest.current, known)
      setContact(next.contact)
      setSaid(next.said)
    }, (e) => setSaid(`Lookup failed: ${e}`)).finally(() => setLooking(false))
  }
  const [said, setSaid] = useState("")
  const [trial, setTrial] = useState<string | null>(null)
  const view = useRef<HTMLCanvasElement>(null)
  const drag = useRef<{ x: number; y: number } | null>(null)
  useEffect(() => {
    readCards().then((kept) => {
      setCards(kept)
      setKey(kept[0]!.key)
    })
    backend.macros(null).then((m) => setMine(m.station), () => {})
  }, [backend])
  useEffect(() => {
    if (!cards) return
    const timer = setTimeout(() => saveCards(cards), 800)
    return () => {
      clearTimeout(timer)
    }
  }, [cards])
  const card = cards?.find((c) => c.key === key) ?? cards?.[0]
  const received = shots.findLast(isWhole)
  const minute = Math.floor(now / 60_000) * 60_000
  const fields = useMemo<Fields>(() => ({ mycall: mine.mycall, mygrid: mine.mygrid, myname: mine.myname, ...contact, ...knownFields(minute, dialHz, format) }), [mine, contact, minute, dialHz, format])
  const [name, width, height, fixed] = formatOf(format)
  const seconds = digital ? (load?.seconds ?? 0) : fixed
  const jpeg = async (canvas: HTMLCanvasElement) => new Promise<Blob>((done, fail) => canvas.toBlob((blob) => (blob ? done(blob) : fail(Error("The picture could not be made"))), "image/jpeg", quality))
  const parcel = (): Parcel => ({ ...form, call: mine.mycall?.trim() ?? "", name: parcelName(mine.mycall?.trim() ?? "", Date.now()) })
  useEffect(() => {
    if (!card) return
    let old = false
    setTrial(null)
    // As it goes out, a digital picture shows what the packing costs.
    const look = async () => {
      const canvas = await paint(card, format, fields, received, !clean)
      return digital && clean ? createImageBitmap(await jpeg(canvas)) : canvas
    }
    look().then((canvas) => {
      if (!old) view.current?.getContext("2d")?.drawImage(canvas, 0, 0)
    })
    // The time depends on how small the picture can be packed.
    const timer = digital && setTimeout(async () => {
      try {
        const { size } = await jpeg(await paint(card, format, fields, received, false))
        const seconds = await backend.parcelSeconds(parcel(), size)
        if (!old) setLoad({ bytes: size, seconds })
      } catch (e) {
        if (!old) setSaid(String(e))
      }
    }, 300)
    return () => {
      old = true
      if (timer) clearTimeout(timer)
    }
  }, [card, format, fields, received, clean, digital, form, quality])
  const change = useCallback((part: (card: Card) => Partial<Card>) => setCards((all) => all && all.map((c) => (c.key === (card?.key ?? 0) ? { ...c, ...part(c) } : c))), [card?.key])
  if (!cards || !card) return null
  const layer = card.layers.find((l) => l.id === picked)
  const set = (part: Partial<Layer>) => change((c) => ({ layers: c.layers.map((l) => (l.id === picked ? ({ ...l, ...part } as Layer) : l)) }))
  const back = (part: Partial<Card["back"]>) => change((c) => ({ back: { ...c.back, ...part } }))
  const add = (one: NewLayer) => {
    const layers = addLayer(card.layers, one)
    change(() => ({ layers }))
    setPicked(layers.at(-1)!.id)
  }
  const choose = async (file: File | undefined, use: (image: Blob) => void) => {
    if (!file) return
    try {
      use(await shrink(file))
      setSaid("")
    } catch {
      setSaid("This image cannot be opened")
    }
  }
  const keep = async () => {
    try {
      const path = await backend.pickSave("sstv-cards.txt")
      if (path === null) return
      await backend.saveText(path, await writeCards(cards))
      setSaid(`Saved ${cards.length} cards`)
    } catch (e) {
      setSaid(e instanceof Error ? e.message : String(e))
    }
  }
  const fetchCards = async (file: File | undefined) => {
    if (!file) return
    try {
      if (file.size > LARGEST_FILE) throw Error("This file is too large for cards")
      const more = parseCards(await file.text(), Math.max(...cards.map((c) => c.key)))
      if (cards.length + more.length > MOST_CARDS) throw Error(`At most ${MOST_CARDS} cards can be kept. Delete some first`)
      setCards([...cards, ...more])
      setKey(more[0]!.key)
      setPicked("back")
      setSaid(`Added ${more.length} cards`)
    } catch (e) {
      setSaid(e instanceof Error ? e.message : String(e))
    }
  }
  const painted = () => paint(card, format, { ...fields, ...knownFields(Date.now(), dialHz, format) }, received, false)
  const finished = async () => {
    const canvas = await painted()
    return rgbText(canvas.getContext("2d")!.getImageData(0, 0, width, height).data)
  }
  const words = wordsOf(card, fields)
  const why = digital && !mine.mycall?.trim() ? "Your callsign is not set. Enter it in Settings, under Station." : digital && !load ? "Measuring the picture…" : whyNot(seconds + 2)
  const title = `${name}: ${words.replace(/\s+/g, " ")}`.trim()
  const transmit = async () => {
    if (!digital) return onSend(format, await finished(), title)
    try {
      onSend("hamdrm", await toBase64(await jpeg(await painted())), title, parcel())
    } catch (e) {
      setSaid(String(e))
    }
  }
  const unnamed = !mine.mycall?.trim() ? "Your callsign is not set. Enter it in Settings, under Station." : !words.toUpperCase().includes(mine.mycall.trim().toUpperCase()) ? "Your callsign is not in the text of this card." : null
  const simulate = async () => {
    setSaid("Making the preview…")
    try {
      const rgb = atob(await backend.rehearse(format, await finished()))
      const image = new ImageData(width, height)
      for (let n = 0, to = 0; n < rgb.length; n++) {
        image.data[to++] = rgb.charCodeAt(n)
        if (n % 3 === 2) image.data[to++] = 255
      }
      const canvas = canvasOf(width, height)
      canvas.getContext("2d")!.putImageData(image, 0, 0)
      setTrial(canvas.toDataURL())
      setSaid("")
    } catch (e) {
      setSaid(String(e))
    }
  }
  const move = (e: PointerEvent<HTMLCanvasElement>) => {
    if (!drag.current) return
    const box = e.currentTarget.getBoundingClientRect()
    const [dx, dy] = [(e.clientX - drag.current.x) / box.width, (e.clientY - drag.current.y) / box.height]
    drag.current = { x: e.clientX, y: e.clientY }
    const within = (v: number, low: number) => Math.min(1, Math.max(low, v))
    if (layer) set({ x: within(layer.x + dx, 0), y: within(layer.y + dy, 0) })
    else if (card.back.image) back({ x: within(card.back.x - 2 * dx, -1), y: within(card.back.y - 2 * dy, -1) })
  }
  const slide = (label: string, value: number, low: number, high: number, put: (v: number) => void) => (
    <label className="flex items-center gap-2">
      <span className="w-20">{label}</span>
      <input type="range" aria-label={label} min={low} max={high} step={0.01} value={value} className="min-w-0 flex-1" onChange={(e) => put(Number(e.target.value))} />
    </label>
  )
  const color = (label: string, value: string, put: (v: string) => void) => (
    <label className="flex items-center gap-1">{label}<input type="color" className="h-6 w-8" value={value} onChange={(e) => put(e.target.value)} /></label>
  )
  const pick = (label: string, use: (image: Blob) => void) => (
    <label className={cn(FIELD, "inline-flex h-7 cursor-pointer items-center focus-within:outline-2")}>
      {label}
      <input type="file" accept="image/*" className="sr-only" onChange={(e) => {
        choose(e.target.files?.[0], use)
        e.target.value = ""
      }} />
    </label>
  )
  const layerName = (l: Layer) => (l.kind === "text" ? l.text.split("\n")[0] || "Text is empty" : l.image ? "Image" : "Newest received picture")
  const left = progress && progress !== "asking" && "endsAt" in progress ? Math.max(0, Math.ceil((progress.endsAt - now) / 1000)) : null
  return (
    <section aria-label="Send a picture" className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto border-line p-2 text-xs max-[959px]:border-t min-[960px]:w-[440px] min-[960px]:flex-none min-[960px]:border-l">
      <div className="flex flex-wrap items-center gap-1">
        <select aria-label="Card" className={cn(FIELD, "min-w-0 flex-1")} value={card.key} onChange={(e) => {
          setKey(Number(e.target.value))
          setPicked("back")
        }}>
          {(Object.keys(STAGES) as Stage[]).map((stage) => (
            <optgroup key={stage} label={STAGES[stage]}>{cards.filter((c) => c.stage === stage).map((c) => <option key={c.key} value={c.key}>{c.name}</option>)}</optgroup>
          ))}
        </select>
        <Button size="sm" variant="ghost" disabled={cards.length >= MOST_CARDS} onClick={() => {
          const next = Math.max(...cards.map((c) => c.key)) + 1
          setCards([...cards, { ...card, key: next, name: `${card.name.slice(0, 26)} copy` }])
          setKey(next)
        }}>Copy</Button>
        <Button size="sm" variant="ghost" disabled={cards.length < 2} onClick={() => setCards(cards.filter((c) => c !== card))}>Delete</Button>
        <Button size="sm" variant="ghost" onClick={onBack}>Received</Button>
      </div>
      <canvas key={format} ref={view} width={width} height={height} role="img" aria-label={`Card: ${words.replace(/\n+/g, ", ") || "no text"}`} className="block h-auto w-full touch-none bg-black" style={{ cursor: "move" }}
        onPointerDown={(e) => {
          drag.current = { x: e.clientX, y: e.clientY }
          e.currentTarget.setPointerCapture(e.pointerId)
        }}
        onPointerMove={move} onPointerUp={() => (drag.current = null)} onPointerCancel={() => (drag.current = null)} />
      <div className="flex flex-wrap items-center gap-2">
        <select aria-label={digital ? "Picture size" : "Format"} className={FIELD} value={format} onChange={(e) => setFormat(e.target.value)}>
          {digital ? Object.entries(DIGITAL_FORMATS).map(([id, [, w, h]]) => <option key={id} value={id}>{w} by {h}</option>) : Object.entries(FORMATS).map(([id, [label, , , s]]) => <option key={id} value={id}>{label}, {Math.round(s)} s</option>)}
        </select>
        {format === "fax480" && <span className="text-muted">Sent in shades of gray</span>}
        {progress ? (
          <Button size="sm" variant="outline" title="Esc" onClick={() => backend.stopSending().catch(() => {})}>Stop transmitting</Button>
        ) : (
          <>
            <Button size="sm" disabled={why !== null} title={why ?? "Transmits this picture once."} onClick={() => void transmit()}>Transmit picture</Button>
            <Button size="sm" variant="outline" disabled={whyNot(30) !== null} title="Transmits a 1900 Hz tone for at most 30 seconds, for adjusting the radio" onClick={onTune}>Tune carrier</Button>
          </>
        )}
        {!digital && <Button size="sm" variant="ghost" onClick={simulate}>Preview weak signal</Button>}
        <label className="flex items-center gap-1"><input type="checkbox" checked={clean} onChange={(e) => setClean(e.target.checked)} />As transmitted</label>
      </div>
      {digital && (
        <div className="flex flex-col gap-1">
          <div className="flex flex-wrap items-center gap-2">
            <label className="flex items-center gap-1">Mode<select className={FIELD} value={form.robustness} onChange={(e) => setForm({ ...form, robustness: e.target.value as Parcel["robustness"] })}>{ROBUSTNESS.map(([id, label]) => <option key={id} value={id}>{label}</option>)}</select></label>
            <label className="flex items-center gap-1">Speed<select className={FIELD} value={form.points} onChange={(e) => setForm({ ...form, points: Number(e.target.value) as Parcel["points"] })}>{POINTS.map(([id, label]) => <option key={id} value={id}>{label}</option>)}</select></label>
            <label className="flex items-center gap-1" title="How much of the picture may be lost on the way. More takes longer.">Spare parts<select className={FIELD} value={form.spare} onChange={(e) => setForm({ ...form, spare: Number(e.target.value) })}>{SPARE.map((label, n) => <option key={label} value={n}>{label}</option>)}</select></label>
          </div>
          {slide("Quality", quality, 0.1, 0.95, setQuality)}
          <p className="text-muted">{load ? `${(load.bytes / 1000).toFixed(1)} kB, ${Math.round(load.seconds)} s to transmit` : "Measuring the picture…"}</p>
        </div>
      )}
      <p role="status" className={cn(progress ? "text-amber" : "text-muted")}>{progress === "asking" ? "Waiting for the transmitter…" : left !== null ? `Sending, ${left} s left` : said || why || unnamed || "Ready"}</p>
      <PowerLine backend={backend} busy={progress !== null} />
      {trial && (
        <figure>
          <img src={trial} alt="Preview of the picture after a weak signal" className="w-full" />
          <figcaption className="text-muted">Preview after a weak signal. Nothing was transmitted.</figcaption>
        </figure>
      )}
      <div className="flex flex-wrap gap-1">
        {CONTACT.map(([field, label]) => (
          <input key={field} aria-label={`Contact: ${label}`} placeholder={label} maxLength={32} className={cn(FIELD, "w-20 font-mono")} value={contact[field] ?? ""} onChange={(e) => setContact({ ...contact, [field]: e.target.value })} />
        ))}
        <Button size="sm" variant="ghost" disabled={looking || !contact.call?.trim()} title="Gets the name, location and grid from FathomLogger, for the empty fields" onClick={lookUp}>{looking ? "Looking up…" : "Look up"}</Button>
        <Button size="sm" variant="ghost" disabled={!Object.values(contact).some(Boolean)} onClick={() => setContact({})}>New contact</Button>
      </div>
      <div className="flex flex-wrap items-center gap-2 border-t border-line pt-2">
        <label className="flex min-w-0 flex-1 items-center gap-1">Name<input className={cn(FIELD, "min-w-0 flex-1")} maxLength={32} value={card.name} onChange={(e) => change(() => ({ name: e.target.value }))} /></label>
        <label className="flex items-center gap-1">For<select className={FIELD} value={card.stage} onChange={(e) => change(() => ({ stage: e.target.value as Stage }))}>{Object.entries(STAGES).map(([id, label]) => <option key={id} value={id}>{label}</option>)}</select></label>
      </div>
      <ul aria-label="Items on the card, from the top" className="border border-line">
        {card.layers.toReversed().map((l) => (
          <li key={l.id}><button type="button" aria-pressed={l.id === picked} className={cn("w-full truncate px-2 py-1 text-left", l.id === picked && "bg-raised")} onClick={() => setPicked(l.id)}>{layerName(l)}</button></li>
        ))}
        <li><button type="button" aria-pressed={!layer} className={cn("w-full px-2 py-1 text-left", !layer && "bg-raised")} onClick={() => setPicked("back")}>Background</button></li>
      </ul>
      <fieldset disabled={card.layers.length >= MOST_LAYERS} className="flex flex-wrap gap-1 disabled:opacity-50">
        <legend className="sr-only">Add to the card</legend>
        <Button size="sm" variant="outline" onClick={() => add({ kind: "text", text: "Text", x: 0.5, y: 0.5, size: 0.12, color: "#ffffff", outline: "#000000", font: "sans", bold: true, align: "center" })}>Add text</Button>
        {pick("Add image…", (image) => add({ kind: "image", image, x: 0.5, y: 0.5, size: 0.4 }))}
        <Button size="sm" variant="outline" onClick={() => add({ kind: "image", image: null, x: 0.75, y: 0.3, size: 0.4 })}>Add received picture</Button>
      </fieldset>
      <div className="order-last flex flex-wrap items-center gap-1 border-t border-line pt-2">
        <span className="text-muted">Move cards to another computer:</span>
        <Button size="sm" variant="ghost" onClick={keep}>Save all…</Button>
        <label className={cn(FIELD, "inline-flex h-7 cursor-pointer items-center focus-within:outline-2")}>
          Add from a file…
          <input type="file" accept=".txt" className="sr-only" onChange={(e) => {
            void fetchCards(e.target.files?.[0])
            e.target.value = ""
          }} />
        </label>
      </div>
      {layer ? (
        <div className="flex flex-col gap-1">
          {layer.kind === "text" && (
            <>
              <textarea aria-label="Text" rows={2} maxLength={200} className={cn(FIELD, "h-auto py-1 font-mono")} value={layer.text} onChange={(e) => set({ text: e.target.value })} />
              <p className="text-muted">Fields: {"{mycall} {mygrid} {myname} {call} {grid} {name} {place} {report} {band} {mhz} {mode} {date} {time}"}. An empty field is left out.</p>
              <div className="flex flex-wrap items-center gap-2">
                <select aria-label="Font" className={FIELD} value={layer.font} onChange={(e) => set({ font: e.target.value as keyof typeof FONTS })}><option value="sans">Sans</option><option value="serif">Serif</option><option value="mono">Fixed width</option></select>
                <select aria-label="Alignment" className={FIELD} value={layer.align} onChange={(e) => set({ align: e.target.value as "left" })}><option value="left">Left</option><option value="center">Center</option><option value="right">Right</option></select>
                <label className="flex items-center gap-1"><input type="checkbox" checked={layer.bold} onChange={(e) => set({ bold: e.target.checked })} />Bold</label>
                {color("Color", layer.color, (v) => set({ color: v }))}
                <label className="flex items-center gap-1"><input type="checkbox" checked={layer.outline !== null} onChange={(e) => set({ outline: e.target.checked ? "#000000" : null })} />Outline</label>
                {layer.outline !== null && color("Outline color", layer.outline, (v) => set({ outline: v }))}
              </div>
            </>
          )}
          {slide("Size", layer.size, 0.04, 1, (size) => set({ size }))}
          {slide("Across", layer.x, 0, 1, (x) => set({ x }))}
          {slide("Down", layer.y, 0, 1, (y) => set({ y }))}
          <div className="flex gap-1">
            <Button size="sm" variant="ghost" disabled={card.layers.at(-1) === layer} onClick={() => change((c) => ({ layers: reorder(c.layers, layer.id, 1) }))}>Forward</Button>
            <Button size="sm" variant="ghost" disabled={card.layers[0] === layer} onClick={() => change((c) => ({ layers: reorder(c.layers, layer.id, -1) }))}>Back</Button>
            <Button size="sm" variant="ghost" onClick={() => {
              change((c) => ({ layers: c.layers.filter((l) => l.id !== layer.id) }))
              setPicked("back")
            }}>Remove</Button>
          </div>
        </div>
      ) : (
        <div className="flex flex-col gap-1">
          <div className="flex flex-wrap items-center gap-2">
            {color("Color", card.back.color, (v) => back({ color: v }))}
            {pick("Choose image…", (image) => back({ image, zoom: 1, x: 0, y: 0 }))}
            {card.back.image && <Button size="sm" variant="ghost" onClick={() => back({ image: null })}>Remove image</Button>}
          </div>
          {card.back.image && (
            <>
              {slide("Zoom", card.back.zoom, 1, 5, (zoom) => back({ zoom }))}
              {slide("Across", card.back.x, -1, 1, (x) => back({ x }))}
              {slide("Down", card.back.y, -1, 1, (y) => back({ y }))}
            </>
          )}
        </div>
      )}
    </section>
  )
}
