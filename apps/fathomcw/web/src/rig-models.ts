// Search over the radio list the installed Hamlib reports. Nothing here
// knows any radio by name: the list always comes from Hamlib at run time.

export type RigModel = {
  id: number
  maker: string
  model: string
  version: string
  status: string
}

/** Rows matching every word of `query` in the maker, model or number, best first. */
export function searchModels(models: RigModel[], query: string, limit = 200): RigModel[] {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean)
  if (!words.length) return sortModels(models).slice(0, limit)
  const scored: { row: RigModel; score: number }[] = []
  for (const row of models) {
    const maker = row.maker.toLowerCase()
    const model = row.model.toLowerCase()
    const id = String(row.id)
    const hay = `${maker} ${model} ${id}`
    // "ic7300" finds "IC-7300": compare without punctuation too.
    const flat = hay.replace(/[^a-z0-9 ]/g, "")
    let score = 0
    let all = true
    for (const word of words) {
      const bare = word.replace(/[^a-z0-9]/g, "")
      if (id === word) score += 50
      else if (model === word || model.replace(/[^a-z0-9]/g, "") === bare) score += 40
      else if (maker.startsWith(word)) score += 10
      else if (model.startsWith(word)) score += 20
      else if (hay.includes(word) || (bare && flat.replace(/ /g, "").includes(bare))) score += 5
      else {
        all = false
        break
      }
    }
    if (all) scored.push({ row, score: score + statusRank(row.status) })
  }
  scored.sort((a, b) => b.score - a.score || compareModels(a.row, b.row))
  return scored.slice(0, limit).map((item) => item.row)
}

function statusRank(status: string) {
  switch (status.toLowerCase()) {
    case "stable":
      return 3
    case "beta":
      return 2
    case "alpha":
    case "new":
      return 1
    default:
      return 0
  }
}

function compareModels(a: RigModel, b: RigModel) {
  return a.maker.localeCompare(b.maker) || a.model.localeCompare(b.model, undefined, { numeric: true }) || a.id - b.id
}

export function sortModels(models: RigModel[]) {
  return [...models].sort(compareModels)
}

export function modelLabel(row: RigModel) {
  return `${row.maker} ${row.model}`
}

/** Icom radios take a CI-V address. */
export function wantsCivAddress(row: RigModel | undefined) {
  return !!row && /icom/i.test(row.maker)
}

/** A network radio is host:port; anything else is a serial port (USB radios included). */
export function isNetworkDevice(device: string) {
  const text = device.trim()
  if (!text || text.startsWith("/") || text.startsWith("\\") || /^COM\d+$/i.test(text)) return false
  const at = text.lastIndexOf(":")
  return at > 0 && /^\d+$/.test(text.slice(at + 1))
}
