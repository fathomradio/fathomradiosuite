// SPDX-License-Identifier: GPL-2.0-or-later

const two = (n: number) => String(n).padStart(2, "0")

/** `03:14:07 UTC`, or `22:14:07 local`. */
export function clockText(ms: number, { local = false, seconds = true }: { local?: boolean; seconds?: boolean } = {}): string {
  const at = new Date(ms)
  const parts = local ? [at.getHours(), at.getMinutes(), at.getSeconds()] : [at.getUTCHours(), at.getUTCMinutes(), at.getUTCSeconds()]
  return `${parts.slice(0, seconds ? 3 : 2).map(two).join(":")} ${local ? "local" : "UTC"}`
}
