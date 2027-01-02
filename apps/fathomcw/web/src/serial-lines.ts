/** How a saved DTR or RTS value shows in the Radio panel. Empty (or missing)
 * is the driver default and passes nothing to rigctld; an explicit choice
 * keeps its meaning. */
export function lineChoice(value: string | undefined): "" | "ON" | "OFF" | "Unset" {
  const upper = (value ?? "").trim().toUpperCase()
  if (upper === "ON" || upper === "HIGH" || upper === "1") return "ON"
  if (upper === "OFF" || upper === "LOW" || upper === "0") return "OFF"
  if (upper === "UNSET") return "Unset"
  return ""
}
