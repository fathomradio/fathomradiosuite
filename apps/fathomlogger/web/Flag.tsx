import { flagOf } from "./flags.ts"

/** An entity's flag before its name. The name says the same, so it is not read out. */
export function Flag({ entity }: { entity: string }) {
  const flag = flagOf(entity)
  return flag ? <span aria-hidden className="mr-1">{flag}</span> : null
}
