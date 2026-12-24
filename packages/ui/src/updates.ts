export type UpdateFile = { name: string; size: number; sha256: string | null }
export type UpdateRelease = {
  version: string
  test: boolean
  page: string
  published: string
  notes: string
  files: UpdateFile[]
}

/** What `fathom_update::Updates` gives. */
export type UpdateView = {
  on: boolean
  test: boolean
  current: string
  newer: UpdateRelease | null
  older: UpdateRelease[]
  checked_ms: number | null
  problem: string | null
}

export const sizeText = (bytes: number) => (bytes < 1e6 ? `${Math.max(1, Math.round(bytes / 1e3))} kB` : `${(bytes / 1e6).toFixed(1)} MB`)

/** One line for the operator. */
export function updateText(view: UpdateView): string {
  const mine = `This is version ${view.current}.`
  if (view.problem) return `${mine} ${view.problem}`
  if (view.newer) return `${mine} ${view.newer.version}${view.newer.test ? ", made for testing," : ""} is out.`
  return view.checked_ms === null ? mine : `${mine} There is no newer one.`
}
