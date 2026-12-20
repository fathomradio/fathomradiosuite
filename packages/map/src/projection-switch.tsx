import { useId } from "react"

import type { LatLon } from "./geo.ts"
import { projectionChoiceId, projectionChoices, type Projection } from "./projection.ts"

export interface ProjectionSwitchProps {
  projection: Projection
  home?: LatLon
  /** Called with the new projection. Reset the view to the whole map with it. */
  onChange: (projection: Projection) => void
  className?: string
}

/**
 * Choose Mercator, Mercator centred on home, or azimuthal equidistant from
 * home. The home-based choices stay visible but disabled, with the reason,
 * until a home is set.
 */
export function ProjectionSwitch({ projection, home, onChange, className }: ProjectionSwitchProps) {
  const id = useId()
  const current = projectionChoiceId(projection)
  return (
    <fieldset className={["flex flex-col gap-1 text-sm", className].filter(Boolean).join(" ")}>
      <legend className="font-semibold">Projection</legend>
      {projectionChoices(home).map((choice) => {
        const input = `${id}-${choice.id}`
        const note = `${input}-note`
        return (
          <div key={choice.id} className="flex items-center gap-2">
            <input
              id={input}
              type="radio"
              name={id}
              checked={current === choice.id}
              disabled={!choice.projection}
              aria-describedby={choice.unavailable ? note : undefined}
              onChange={() => choice.projection && onChange(choice.projection)}
            />
            <label htmlFor={input} className={choice.projection ? undefined : "text-muted"}>
              {choice.label}
            </label>
            {choice.unavailable ? (
              <span id={note} className="text-xs text-muted">
                {choice.unavailable}
              </span>
            ) : null}
          </div>
        )
      })}
    </fieldset>
  )
}
