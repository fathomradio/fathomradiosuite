// What a broadcast station says about itself.

export interface About {
  /** The code by which a receiver knows the station. */
  identity: string
  /** Call letters worked out from that code, in the Americas. */
  call: string | null
  /** Everything that was sent as the name, the newest last. */
  names: string[]
  /** The name so far, with `_` for what is missing. */
  partialName: string | null
  kind: string | null
  text: string | null
  complete: boolean
  traffic: boolean
  /** It is being read now. */
  now: boolean
}

export const readAbout = (json: string) => JSON.parse(json) as About | null

/** The name to show. Slogans that take turns are no name, so then the code or
 * the call letters stand here. */
export function title(a: About): string {
  const code = a.call ?? `Station ${a.identity}`
  if (a.names.length > 1) return code
  const name = a.names[0] ?? a.partialName
  return name ? (a.call && a.call !== name ? `${name} (${a.call})` : name) : code
}
