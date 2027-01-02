import { Button } from "@fathom/ui"
import { useState } from "react"

import { ssdvName, ssdvText, type Ssdv } from "./ssdv.ts"

/** Pictures that came in packets, above the packets. */
export function SsdvPanel({ pictures, onSave, onDelete }: { pictures: Ssdv[]; onSave: (name: string, jpeg: string) => void; onDelete: (key: string) => void }) {
  /** Null follows the newest one. */
  const [picked, setPicked] = useState<string | null>(null)
  const [said, setSaid] = useState("")
  const found = pictures.findIndex((p) => p.key === picked)
  const at = found < 0 ? pictures.length - 1 : found
  const shown = pictures[at]
  if (!shown) return null
  const src = `data:image/jpeg;base64,${shown.jpeg}`
  const go = (n: number) => {
    setSaid("")
    setPicked(n === pictures.length - 1 ? null : pictures[n]!.key)
  }
  const copy = async () => {
    // The clipboard takes only PNG.
    const png = async () => {
      const image = new Image()
      image.src = src
      await image.decode()
      const canvas = document.createElement("canvas")
      ;[canvas.width, canvas.height] = [shown.width, shown.height]
      canvas.getContext("2d")!.drawImage(image, 0, 0)
      return new Promise<Blob>((done, fail) => canvas.toBlob((blob) => (blob ? done(blob) : fail(new Error("no picture")))))
    }
    try {
      await navigator.clipboard.write([new ClipboardItem({ "image/png": png() })])
      setSaid("Copied")
    } catch {
      setSaid("Could not copy")
    }
  }
  return (
    <section aria-label="Pictures in packets" className="flex shrink-0 flex-col gap-1 border-b border-line p-2 text-xs">
      <img src={src} alt={ssdvText(shown)} className="max-h-64 w-full bg-black object-contain" />
      <p>{ssdvText(shown)}</p>
      <div className="flex flex-wrap items-center gap-1">
        <Button size="sm" variant="outline" className="h-6" onClick={() => onSave(ssdvName(shown), shown.jpeg)}>Save…</Button>
        <Button size="sm" variant="ghost" className="h-6" onClick={copy}>Copy</Button>
        <Button size="sm" variant="ghost" className="h-6" onClick={() => {
          setPicked(null)
          onDelete(shown.key)
        }}>Delete</Button>
        <span role="status" className="text-muted">{said}</span>
        {pictures.length > 1 && (
          <span className="ml-auto flex items-center gap-1">
            <Button size="sm" variant="ghost" className="h-6 px-1" aria-label="Previous picture" disabled={at === 0} onClick={() => go(at - 1)}>◂</Button>
            {at + 1} of {pictures.length}
            <Button size="sm" variant="ghost" className="h-6 px-1" aria-label="Next picture" disabled={at === pictures.length - 1} onClick={() => go(at + 1)}>▸</Button>
          </span>
        )}
      </div>
    </section>
  )
}
