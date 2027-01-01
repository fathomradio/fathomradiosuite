import { useId, useRef, useState, type KeyboardEvent } from "react"

import {
  describeRow,
  formatAge,
  formatBearing,
  formatDistance,
  nextIndex,
  type StationRow,
} from "./stations.ts"

export interface StationListProps {
  rows: readonly StationRow[]
  /** Key of the selected row, shared with the map and band map. */
  selectedKey?: string
  /**
   * Called when the operator selects a row by click, Enter or Space.
   * Selection only highlights. Tuning and logging are separate actions.
   */
  onSelect?: (row: StationRow) => void
  /** Accessible name for the list. */
  label?: string
  distanceUnit?: "km" | "mi"
  className?: string
}

/**
 * Keyboard-accessible station list. Arrow keys, Home, End, Page Up and Page
 * Down move the active row; Enter or Space selects it. Freshness, prediction
 * and unknown location are shown as text, not by colour alone.
 */
export function StationList({
  rows,
  selectedKey,
  onSelect,
  label = "Stations",
  distanceUnit = "km",
  className,
}: StationListProps) {
  const id = useId()
  const listRef = useRef<HTMLUListElement>(null)
  const selectedIndex = rows.findIndex((row) => row.key === selectedKey)
  const [active, setActive] = useState(-1)
  const activeIndex = active >= 0 && active < rows.length ? active : selectedIndex
  const optionId = (index: number) => `${id}-row-${index}`

  function onKeyDown(event: KeyboardEvent<HTMLUListElement>) {
    if ((event.key === "Enter" || event.key === " ") && activeIndex >= 0) {
      event.preventDefault()
      onSelect?.(rows[activeIndex]!)
      return
    }
    const next = nextIndex(activeIndex, event.key, rows.length)
    if (next === undefined) return
    event.preventDefault()
    setActive(next)
    listRef.current?.querySelector(`#${CSS.escape(optionId(next))}`)?.scrollIntoView({ block: "nearest" })
  }

  if (rows.length === 0) {
    return (
      <p className={["text-sm text-muted", className].filter(Boolean).join(" ")} role="status">
        No stations to show.
      </p>
    )
  }

  return (
    <ul
      ref={listRef}
      role="listbox"
      aria-label={label}
      aria-activedescendant={activeIndex >= 0 ? optionId(activeIndex) : undefined}
      tabIndex={0}
      onKeyDown={onKeyDown}
      className={[
        "max-h-full overflow-auto rounded-md border border-line bg-panel text-sm text-ink outline-none focus-visible:ring-2 focus-visible:ring-amber",
        className,
      ]
        .filter(Boolean)
        .join(" ")}
    >
      {rows.map((row, index) => {
        const o = row.observation
        const selected = row.key === selectedKey
        const where =
          row.location.kind === "area"
            ? row.location.locator
            : row.location.kind === "point"
              ? `${row.location.position.lat.toFixed(2)}, ${row.location.position.lon.toFixed(2)}`
              : "unknown"
        return (
          <li
            key={row.key}
            id={optionId(index)}
            role="option"
            aria-selected={selected}
            aria-label={describeRow(row)}
            onClick={() => {
              setActive(index)
              onSelect?.(row)
            }}
            className={[
              "grid cursor-default grid-cols-[minmax(6rem,1fr)_6rem_5rem_3.5rem_5rem] items-baseline gap-2 border-b border-line px-3 py-1.5 last:border-b-0",
              selected ? "bg-wash font-medium" : "",
              index === activeIndex ? "outline outline-1 -outline-offset-1 outline-amber" : "",
              row.fresh ? "" : "text-muted",
            ].join(" ")}
          >
            <span className="truncate font-mono">
              {o.label}
              {o.predicted ? <span className="ml-1 text-xs uppercase">pred</span> : null}
              {o.estimated && row.location.kind !== "unknown" ? <span className="ml-1 text-xs uppercase" title="Approximate position">est</span> : null}
            </span>
            <span className="truncate font-mono text-xs">{where}</span>
            <span className="text-right tabular-nums">{formatDistance(row.distanceKm, distanceUnit)}</span>
            <span className="text-right tabular-nums">{formatBearing(row.bearing, row.bearingUndefined)}</span>
            <span className="text-right text-xs tabular-nums">
              {row.fresh ? formatAge(row.ageSeconds) : `stale ${formatAge(row.ageSeconds)}`}
            </span>
          </li>
        )
      })}
    </ul>
  )
}
