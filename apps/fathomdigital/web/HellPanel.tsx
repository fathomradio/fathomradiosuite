import { useLayoutEffect, useRef } from "react"
import { Button } from "@fathom/ui"

import { utcTime } from "./decodes.ts"
import { about, HELL, inked, rowsOf, stripName, type Line } from "./strips.ts"

const image = (line: Line) => new ImageData(inked(line), HELL[line.mode]!.line, rowsOf(line))

function Strip({ line }: { line: Line }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const { line: wide, wide: wider } = HELL[line.mode]!
  useLayoutEffect(() => canvas.current?.getContext("2d")?.putImageData(image(line), 0, 0), [line])
  return (
    <li className="flex flex-col">
      <span className="font-mono text-xs text-muted">{utcTime(line.atMs)}</span>
      <canvas ref={canvas} role="img" aria-label={about(line)} width={wide} height={rowsOf(line)} className="w-full rounded-sm bg-white" style={{ aspectRatio: `${wide * wider} / ${rowsOf(line)}` }} />
    </li>
  )
}

/** The letters of Hell as they come in. */
export function HellPanel({ mode, lines, running, onClear, onSave }: {
  mode: string
  lines: Line[]
  running: boolean
  onClear: () => void
  onSave: (name: string, png: Blob) => Promise<void>
}) {
  const shown = lines.filter((l) => l.shades.length)
  const list = useRef<HTMLOListElement>(null)
  // Stays at the end, unless the operator reads further up.
  const atEnd = useRef(true)
  const newest = shown.at(-1)
  useLayoutEffect(() => {
    if (atEnd.current && list.current) list.current.scrollTop = list.current.scrollHeight
  }, [newest])
  const save = async () => {
    const canvas = document.createElement("canvas")
    const scale = 2
    canvas.width = Math.round(HELL.hell!.line * HELL.hell!.wide) * scale
    canvas.height = shown.reduce((sum, line) => sum + rowsOf(line) + 4, 0) * scale
    const paper = canvas.getContext("2d")!
    paper.fillStyle = "white"
    paper.fillRect(0, 0, canvas.width, canvas.height)
    let at = 0
    for (const line of shown) {
      const one = document.createElement("canvas")
      one.width = HELL[line.mode]!.line
      one.height = rowsOf(line)
      one.getContext("2d")!.putImageData(image(line), 0, 0)
      paper.drawImage(one, 0, at * scale, canvas.width, rowsOf(line) * scale)
      at += rowsOf(line) + 4
    }
    const png = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/png"))
    if (png) await onSave(stripName(shown[0]!.atMs), png)
  }
  return (
    <section aria-label={HELL[mode]!.name} className="flex min-h-0 flex-1 flex-col gap-3 border-line p-4 text-sm max-[959px]:border-t min-[960px]:w-[360px] min-[960px]:flex-none min-[960px]:border-l">
      <div className="flex items-center justify-between gap-2">
        <h2 className="font-medium">Received</h2>
        <div className="flex gap-2">
          <Button size="sm" variant="outline" disabled={!shown.length} onClick={() => void save()}>Save…</Button>
          <Button size="sm" variant="outline" disabled={!shown.length} onClick={onClear}>Clear</Button>
        </div>
      </div>
      {!shown.length && <p role="status" className="text-muted">{running ? "Click a signal on the waterfall" : "Receive is off"}</p>}
      <ol ref={list} tabIndex={0} aria-label="Letters" className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto" onScroll={(e) => {
        const l = e.currentTarget
        atEnd.current = l.scrollHeight - l.scrollTop - l.clientHeight < 40
      }}>
        {shown.map((line) => <Strip key={line.key} line={line} />)}
      </ol>
      <p className="text-xs text-muted">{HELL[mode]!.twice ? "Each line is shown twice, so that one of the two is whole. " : "Letters that stand on their heads come from the other sideband. Stations usually send this on LSB. "}Read it by eye: Hell sends pictures of letters.</p>
    </section>
  )
}
