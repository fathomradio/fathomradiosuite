import { readUnits, type Units } from "@fathom/ui/units"
import { createContext } from "react"

const UNITS_KEY = "fathomlogger.units"

/** Kilometers or miles, for every distance in the window. */
export const UnitsContext = createContext<Units>("metric")
export const keptUnits = () => readUnits(localStorage.getItem(UNITS_KEY))
export const keepUnits = (units: Units) => localStorage.setItem(UNITS_KEY, units)
