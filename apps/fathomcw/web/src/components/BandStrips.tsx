import { useEffect, useRef, useState, type RefObject } from "react"

import { callsIn, noiseOf, PICTURE_LINES, type BandPictures } from "../band-pictures"

type Band = { index: number; label: string }
type Spots = { callsign: string; rfHz?: number; seenAt: number }[]

/** A small live waterfall for each band that is not drawn in full. */
export function BandStrips({ pictures, bands, spots, palette, onShow }: { pictures: RefObject<BandPictures>; bands: Band[]; spots: Spots; palette: Uint32Array; onShow: (index: number) => void }) {
  return (
    <div className="flex max-h-60 flex-col overflow-y-auto border-t border-line" role="group" aria-label="Other bands">
      {bands.map((band) => (
        <Strip key={band.index} band={band} pictures={pictures} spots={spots} palette={palette} onShow={onShow} />
      ))}
    </div>
  )
}

/** Decibels from the noise to the strongest color. */
const RANGE_DB = 32

function Strip({ band, pictures, spots, palette, onShow }: { band: Band; pictures: RefObject<BandPictures>; spots: Spots; palette: Uint32Array; onShow: (index: number) => void }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const [edges, setEdges] = useState<{ lowHz: number; highHz: number } | null>(null)
  useEffect(() => {
    const draw = () => {
      const picture = pictures.current.get(band.index, Date.now())
      setEdges((old) => (picture ? (old?.lowHz === picture.lowHz && old.highHz === picture.highHz ? old : { lowHz: picture.lowHz, highHz: picture.highHz }) : null))
      const element = canvas.current
      const context = element?.getContext("2d")
      if (!element || !context || !picture) return
      const width = picture.lines[0].length
      if (element.width !== width) element.width = width
      const image = context.createImageData(width, PICTURE_LINES)
      const pixels = new Uint32Array(image.data.buffer).fill(palette[0])
      const noise = noiseOf(picture.lines)
      picture.lines.forEach((line, n) => {
        // The newest line is at the top, as on the large waterfall.
        const row = (picture.lines.length - 1 - n) * width
        for (let x = 0; x < width; x += 1) pixels[row + x] = palette[Math.round(Math.min(1, Math.max(0, (line[x] - noise) / RANGE_DB)) * 255)]
      })
      context.putImageData(image, 0, 0)
    }
    draw()
    const timer = window.setInterval(draw, 250)
    return () => window.clearInterval(timer)
  }, [band.index, pictures, palette])
  const khz = (hz: number) => (hz / 1000).toFixed(0)
  return (
    <button type="button" className="relative block h-[72px] w-full shrink-0 cursor-pointer overflow-hidden border-b border-line bg-black text-left" title={`${band.label}. Click to show this band in full. All bands are decoded all the time.`} aria-label={`Show ${band.label}`} data-band-strip={band.index} onClick={() => onShow(band.index)}>
      <canvas ref={canvas} height={PICTURE_LINES} aria-hidden="true" className="absolute inset-0 h-full w-full" style={{ visibility: edges ? "visible" : "hidden" }} />
      <span className="absolute bottom-1 left-1 rounded bg-black/70 px-1 font-mono text-[10px] leading-4 text-white">
        {band.label}
        {edges ? ` · ${khz(edges.lowHz)} to ${khz(edges.highHz)} kHz` : " · no signal from its receiver"}
      </span>
      {edges
        ? callsIn(edges, spots, 0.09).map(({ call, left }) => (
            <span key={call} className="absolute top-1 -translate-x-1/2 rounded border border-white/40 bg-black/70 px-1 font-mono text-[10px] leading-4 text-white" style={{ left: `${left * 100}%` }}>
              {call}
            </span>
          ))
        : null}
    </button>
  )
}
