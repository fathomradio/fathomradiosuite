import { useLayoutEffect, useRef } from "react"
import { Button } from "@fathom/ui"

import { utcTime } from "./decodes.ts"
import { about, inked, LINE, SHADES, stripName, type Line } from "./strips.ts"

/** A dot is one and a half times as high as it is wide. */
const WIDE = 8 / 3

const image = (line: Line) => new ImageData(inked(line), LINE, 2 * SHADES)

function Strip({ line }: { line: Line }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  useLayoutEffect(() => canvas.current?.getContext("2d")?.putImageData(image(line), 0, 0), [line])
  return (
    <li className="flex flex-col">
      <span className="font-mono text-xs text-muted">{utcTime(line.atMs)}</span>
      <canvas ref={canvas} role="img" aria-label={about(line)} width={LINE} height={2 * SHADES} className="w-full rounded-sm bg-white" style={{ aspectRatio: `${LINE * WIDE} / ${2 * SHADES}` }} />
    </li>
  )
}

/** The letters of Feld-Hell as they come in, each twice, one above the other. */
export function HellPanel({ lines, running, onClear, onSave }: {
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
    canvas.width = Math.round(LINE * WIDE) * scale
    canvas.height = shown.length * (2 * SHADES + 4) * scale
    const paper = canvas.getContext("2d")!
    paper.fillStyle = "white"
    paper.fillRect(0, 0, canvas.width, canvas.height)
    for (const [n, line] of shown.entries()) {
      const one = document.createElement("canvas")
      one.width = LINE
      one.height = 2 * SHADES
      one.getContext("2d")!.putImageData(image(line), 0, 0)
      paper.drawImage(one, 0, n * (2 * SHADES + 4) * scale, canvas.width, 2 * SHADES * scale)
    }
    const png = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/png"))
    if (png) await onSave(stripName(shown[0]!.atMs), png)
  }
  return (
    <section aria-label="Feld-Hell" className="flex min-h-0 flex-1 flex-col gap-3 border-line p-4 text-sm max-[959px]:border-t min-[960px]:w-[360px] min-[960px]:flex-none min-[960px]:border-l">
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
      <p className="text-xs text-muted">Each line is shown twice, so that one of the two is whole. Read it by eye: Feld-Hell sends pictures of letters.</p>
    </section>
  )
}
