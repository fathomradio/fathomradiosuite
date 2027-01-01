import { useId } from "react"

import { formatBearing, type StationRow } from "./stations.ts"
import { pointRequest, type PointRequestJson } from "./pointing.ts"

export interface PointButtonProps {
  /** The selected row. Selecting alone never sends anything. */
  row: StationRow | undefined
  /** Send `{ type: "point_request", request }` to the station. */
  onRequest: (event: { type: "point_request"; request: PointRequestJson }) => void
  /** A fresh request id for each press. */
  newRequestId?: () => string
  className?: string
}

/**
 * Explicit "point the antenna here" buttons, short and long path. Pressing
 * one only asks: the station relays the request to the station owner's
 * rotator controller, which decides whether anything moves.
 */
export function PointButton({ row, onRequest, newRequestId = () => crypto.randomUUID(), className }: PointButtonProps) {
  const id = useId()
  const probe = row ? pointRequest(row, { requestId: "probe" }) : { unavailable: "Select a station first" }
  const reason = "unavailable" in probe ? probe.unavailable : undefined
  const press = (longPath: boolean) => {
    if (!row) return
    const result = pointRequest(row, { requestId: newRequestId(), longPath })
    if ("request" in result) onRequest({ type: "point_request", request: result.request })
  }
  return (
    <div role="group" aria-labelledby={`${id}-label`} aria-describedby={`${id}-note`} className={className}>
      <span id={`${id}-label`} className="font-semibold">
        Point antenna
      </span>{" "}
      <button type="button" disabled={!!reason} onClick={() => press(false)}>
        Short path{row?.bearing !== undefined && !reason ? ` ${formatBearing(row.bearing)}` : ""}
      </button>{" "}
      <button type="button" disabled={!!reason} onClick={() => press(true)}>
        Long path{row?.longPathBearing !== undefined && !reason ? ` ${formatBearing(row.longPathBearing)}` : ""}
      </button>
      <p id={`${id}-note`} className="text-xs text-muted">
        {reason ?? "Sends a request to the station. The antenna turns only after someone approves it there."}
      </p>
    </div>
  )
}
