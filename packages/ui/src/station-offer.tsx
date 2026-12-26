import { useEffect, useState } from "react"

import { Button } from "./button"
import { cn } from "./cn"
import { identityOffer, type OwnIdentity, type StationIdentity } from "./identity.ts"

type Props = {
  /** Ask the station on this computer: `fathom_ipc::identity_of`. Null when there is none. */
  ask: () => Promise<StationIdentity | null>
  /** What the app has now. Leave out what it does not use. */
  own: OwnIdentity
  /** The operator takes these from the station panel. */
  onUse: (take: OwnIdentity) => void
  className?: string
}

/**
 * Offers the callsign, grid, height, units and theme that the operator wrote on the station
 * panel. The app keeps its own until the button is pressed. Shows nothing
 * without a station.
 */
export function StationOffer({ ask, own, onUse, className }: Props) {
  const [kept, setKept] = useState<StationIdentity | null>(null)
  useEffect(() => {
    let over = false
    const look = () => void ask().then((got) => over || setKept(got), () => over || setKept(null))
    look()
    // The operator may have written it in the browser meanwhile.
    window.addEventListener("focus", look)
    return () => {
      over = true
      window.removeEventListener("focus", look)
    }
  }, [ask])
  const offer = identityOffer(kept, own)
  if (!offer) return null
  const same = Object.keys(offer.take).length === 0
  return (
    <div className={cn("flex flex-wrap items-center gap-2 text-sm", className)}>
      <span role="status" className="text-muted">
        {same ? `The same as on the station panel: ${offer.text}` : `The station panel has ${offer.text}`}
      </span>
      {!same && (
        <Button size="sm" variant="outline" onClick={() => onUse(offer.take)}>
          Use what the station has
        </Button>
      )}
    </div>
  )
}
