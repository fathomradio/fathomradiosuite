import { isThemeName, themeLabel, type ThemeName } from "@fathom/theme/names"
import type { Units } from "./units.ts"

/** Whose station it is, as the operator wrote it on the station panel (`fathom_ipc::StationIdentity`). */
export type StationIdentity = { call: string; grid: string; height_m?: number | null; units?: string; theme?: string }

/** What an app has of it now. Leave out what the app does not use. */
export type OwnIdentity = { call?: string; grid?: string; height_m?: number | null; units?: Units; theme?: ThemeName }

export type IdentityOffer = {
  /** What the station panel says that this app uses. */
  text: string
  /** Where it differs from the app. Empty when nothing does. */
  take: OwnIdentity
}

/** What the station panel has for this app. Null when that is nothing. */
export function identityOffer(kept: StationIdentity | null, own: OwnIdentity): IdentityOffer | null {
  if (!kept) return null
  const says: string[] = []
  const take: OwnIdentity = {}
  if (own.call !== undefined && kept.call) {
    says.push(kept.call)
    if (own.call.trim().toUpperCase() !== kept.call) take.call = kept.call
  }
  if (own.grid !== undefined && kept.grid) {
    says.push(kept.grid)
    if (own.grid.trim().toUpperCase() !== kept.grid.toUpperCase()) take.grid = kept.grid
  }
  if (own.height_m !== undefined && kept.height_m != null) {
    says.push(`${kept.height_m} m above sea level`)
    if (own.height_m !== kept.height_m) take.height_m = kept.height_m
  }
  if (own.units !== undefined && (kept.units === "metric" || kept.units === "imperial")) {
    says.push(`${kept.units} units`)
    if (own.units !== kept.units) take.units = kept.units
  }
  if (own.theme !== undefined && isThemeName(kept.theme)) {
    says.push(`the theme ${themeLabel(kept.theme)}`)
    if (own.theme !== kept.theme) take.theme = kept.theme
  }
  return says.length ? { text: says.join(", "), take } : null
}
