// Passes as an iCalendar file (RFC 5545). The file holds no location, since
// calendars are often shared or synchronized.
import { clock, compass, type Pass } from "./passes.ts"

export interface Reminder {
  /** Minutes before the pass. */
  leadMin: number
  /** Only passes that peak at least this high remind. */
  minPeak: number
}

const stamp = (utc: number) => new Date(Math.round(utc) * 1000).toISOString().slice(0, 19).replace(/[-:]/g, "") + "Z"

const escaped = (text: string) => text.replace(/[\\;,]/g, c => `\\${c}`).replace(/\r?\n/g, "\\n")

/** Lines may hold 75 octets. A longer one goes on after a line break and a space. */
export function fold(line: string): string {
  const bytes = new TextEncoder()
  const out: string[] = []
  let part = ""
  let size = 0
  for (const c of line) {
    const n = bytes.encode(c).length
    if (size + n > 75) {
      out.push(part)
      part = " "
      size = 1
    }
    part += c
    size += n
  }
  return [...out, part].join("\r\n")
}

/**
 * A calendar of the passes that have not begun by `now`. `epochs` gives the
 * age of each satellite's elements.
 */
export function calendar(passes: readonly Pass[], epochs: ReadonlyMap<number, number>, reminder: Reminder, now: number): string {
  const lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Fathom//FathomSatellite//EN", "CALSCALE:GREGORIAN"]
  for (const p of passes) {
    if (p.upAtStart || p.start <= now) continue
    const peak = Math.round(p.peakElevation)
    const epoch = epochs.get(p.satellite)
    const about = [
      `Rises ${Math.round(p.startAzimuth)}° ${compass(p.startAzimuth)}, peaks at ${peak}° in the ${compass(p.peakAzimuth)} at ${clock(p.peak, false)}`,
      p.upAtEnd ? "Still up when the search ends" : `Sets ${Math.round(p.endAzimuth)}° ${compass(p.endAzimuth)}`,
      `Predicted${epoch === undefined ? "" : ` from elements of ${clock(epoch, false).slice(0, 10)}`}. Check again closer to the time.`,
    ].join("\n")
    lines.push(
      "BEGIN:VEVENT",
      `UID:${p.satellite}-${Math.round(p.start)}@fathomsatellite`,
      `DTSTAMP:${stamp(now)}`,
      `DTSTART:${stamp(p.start)}`,
      `DTEND:${stamp(p.end)}`,
      `SUMMARY:${escaped(`${p.name} pass, ${peak}°`)}`,
      `DESCRIPTION:${escaped(about)}`,
      "TRANSP:TRANSPARENT",
    )
    if (p.peakElevation >= reminder.minPeak) {
      lines.push("BEGIN:VALARM", "ACTION:DISPLAY", `DESCRIPTION:${escaped(`${p.name} rises in the ${compass(p.startAzimuth)}`)}`, `TRIGGER:-PT${reminder.leadMin}M`, "END:VALARM")
    }
    lines.push("END:VEVENT")
  }
  return [...lines, "END:VCALENDAR", ""].map(fold).join("\r\n")
}
