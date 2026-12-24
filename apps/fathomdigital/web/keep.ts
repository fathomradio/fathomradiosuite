// Received pictures and charts as files.

import { isOpen as isComing, type Chart } from "./charts.ts"
import { isOpen, type Shot } from "./shots.ts"

/** The keys of those that are coming in. */
export interface Coming {
  shots: number[]
  charts: number[]
}

/** Those that were coming in and are not any more. Tests are left out, and so are those read back at the start. */
export function justOver(coming: Coming, shots: Shot[], charts: Chart[]): { shots: Shot[]; charts: Chart[]; coming: Coming } {
  return {
    shots: shots.filter((s) => !isOpen(s) && !s.test && s.rows > 0 && coming.shots.includes(s.key)),
    charts: charts.filter((c) => !isComing(c) && !c.test && c.rows > 0 && coming.charts.includes(c.key)),
    coming: { shots: shots.filter(isOpen).map((s) => s.key), charts: charts.filter(isComing).map((c) => c.key) },
  }
}

export function toPng(rgba: Uint8ClampedArray<ArrayBuffer>, width: number, height: number): Promise<Blob> {
  const canvas = document.createElement("canvas")
  canvas.width = width
  canvas.height = height
  canvas.getContext("2d")!.putImageData(new ImageData(rgba, width, height), 0, 0)
  return new Promise((done, fail) => canvas.toBlob((blob) => (blob ? done(blob) : fail(Error("The picture could not be made"))), "image/png"))
}

export async function toBase64(blob: Blob): Promise<string> {
  const bytes = new Uint8Array(await blob.arrayBuffer())
  let raw = ""
  for (let n = 0; n < bytes.length; n += 8192) raw += String.fromCharCode(...bytes.subarray(n, n + 8192))
  return btoa(raw)
}
