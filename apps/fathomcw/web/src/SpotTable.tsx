import { spotActivity, type SpotQuery, type SpotSort } from "./spots-view"

/** What the station is doing: calling CQ, answering someone, a beacon. */
export function ActivityTag({ spot }: { spot: { text: string; callsign: string } }) {
  const activity = spotActivity(spot)
  if (!activity.tag) return null
  if (activity.tag === "QSO") {
    return (
      <span className="ml-1.5 text-[9px] text-muted" title={`Working ${activity.to}`}>
        {/* A separate word, so the call and the tag do not run together when read or copied. */}
        <span className="sr-only"> working </span>
        <span aria-hidden="true"> → </span>
        {activity.to}
      </span>
    )
  }
  const label = activity.tag === "BEACON" ? "BCN" : activity.tag
  const spoken = activity.tag === "BEACON" ? "beacon" : activity.tag === "CQ" ? "calling CQ" : activity.tag
  return (
    <span className="ml-1.5 text-[9px] text-muted">
      <span className="sr-only"> {spoken}</span>
      <span aria-hidden="true"> {label}</span>
    </span>
  )
}

export function SpotHead({
  label,
  hint,
  sort,
  query,
  onSort,
}: {
  label: string
  hint?: string
  sort: SpotSort
  query: SpotQuery
  onSort: (sort: SpotSort) => void
}) {
  const active = query.sort === sort
  const mark = active ? (query.descending ? " ↓" : " ↑") : ""
  const order = sort === "utc" ? (query.descending ? "newest first" : "oldest first") : sort === "call" ? (query.descending ? "Z to A" : "A to Z") : query.descending ? "high to low" : "low to high"
  return (
    <th className="px-3 py-2 font-medium" aria-sort={active ? (query.descending ? "descending" : "ascending") : "none"}>
      <button
        className="-mx-1 min-h-8 whitespace-nowrap px-1 tracking-wide"
        type="button"
        title={`${hint ? `${hint}. ` : ""}${active ? `Sorted ${order}. Click to reverse.` : `Click to sort by ${label}.`}`}
        onClick={() => onSort(sort)}
      >
        {label}
        {mark}
      </button>
    </th>
  )
}
