import { turned, type Sort } from "./sorting.ts"

/** A column heading that sorts its table. */
export function SortHead<K extends string>({ by, title, sort, className, onSort }: {
  by: K
  title: string
  sort: Sort<K>
  className: string
  onSort: (next: Sort<K>) => void
}) {
  const now = sort?.by === by ? (sort.down ? "descending" : "ascending") : "none"
  return (
    <th scope="col" aria-sort={now} className={className}>
      <button type="button" title="Sort" className="whitespace-nowrap font-medium" onClick={() => onSort(turned(sort, by))}>
        {title}<span aria-hidden>{now === "ascending" ? " ▲" : now === "descending" ? " ▼" : ""}</span>
      </button>
    </th>
  )
}
