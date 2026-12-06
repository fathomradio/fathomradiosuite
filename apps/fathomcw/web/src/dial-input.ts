/**
 * The dial box as typed: "7030.5", "7030,5", "14.025" (MHz), "7025".
 * `null` while the text is not a frequency yet ("", "7030.", "-").
 * No amateur band is below 100 kHz, so a smaller number is MHz.
 */
export function parseDialKhz(text: string): number | null {
  const clean = text.trim().replace(",", ".")
  if (!/^\d+(\.\d+)?$/.test(clean)) return null
  const value = Number(clean)
  if (!(value > 0)) return null
  const khz = value < 100 ? value * 1000 : value
  return Number(khz.toFixed(3))
}
