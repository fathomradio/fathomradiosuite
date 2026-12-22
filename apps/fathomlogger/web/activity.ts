/** When a station was there, as `2026-12-17 1944–1952`. The day is repeated only when it changed. */
export function stayText(since: string | null, at: string): string {
  if (!since) return at
  return `${since}–${since.slice(0, 10) === at.slice(0, 10) ? at.slice(11) : at}`
}
