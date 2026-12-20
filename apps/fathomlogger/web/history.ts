/** Refresh the active search after an import or station event. An earlier
 * request must never replace a newer set of rows used for bulk changes. */
export function historySearch<T>(search: (query: string) => Promise<T[]>, show: (rows: T[]) => void, report: (error: string) => void) {
  let active = ""
  let sequence = 0
  return async (query?: string) => {
    if (query !== undefined) {
      active = query.trim()
      show([])
    }
    const request = ++sequence
    try {
      const found = await search(active)
      if (request === sequence) show(found)
    } catch (error) {
      if (request === sequence) {
        show([])
        report(String(error))
      }
    }
  }
}
