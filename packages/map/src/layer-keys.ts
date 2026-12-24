/** Keys 1 to 9 for an app's own layers on the map. Pure functions with no DOM. */

/** The layer that `key` turns on or off. */
export function layerOf<T>(key: string, layers: readonly T[]): T | undefined {
  return /^[1-9]$/.test(key) ? layers[Number(key) - 1] : undefined
}

/** What the keys do, to add to a spoken label. Empty without layers. */
export function layerHelp(layers: readonly { name: string }[]): string {
  if (!layers.length) return ""
  return ` ${layers.slice(0, 9).map((l, k) => `${k + 1} ${l.name}`).join(", ")}: turn a layer on or off.`
}
