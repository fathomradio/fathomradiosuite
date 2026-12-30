// SPDX-License-Identifier: GPL-2.0-or-later

/** One recording of the shared list, as `fathom_recordings::Found` is written. */
export type RecordingEntry = {
  id: string
  /** None while the file cannot be reached. */
  bytes: number | null
  file: string
  kind: "audio" | "iq" | "contact"
  from: string
  /** UTC milliseconds since 1970. Zero is not known. */
  start_ms: number
  seconds: number
  freq_hz?: number
  mode?: string
  call?: string
  note?: string
}

export const RECORDING_KINDS: Record<RecordingEntry["kind"], string> = { audio: "Audio", iq: "I/Q", contact: "Contact" }

/** The file's own name, on any system. */
export const fileName = (file: string) => file.split(/[/\\]/).pop() ?? file

/** `45 s`, `12 min`, `2 h 5 min`. */
export function lengthText(seconds: number): string {
  if (seconds < 59.5) return `${Math.round(seconds)} s`
  const minutes = Math.round(seconds / 60)
  if (minutes < 60) return `${minutes} min`
  return minutes % 60 ? `${Math.floor(minutes / 60)} h ${minutes % 60} min` : `${minutes / 60} h`
}

/** `2026-01-31 14:05 UTC`. */
export const startText = (ms: number) => (ms > 0 ? `${new Date(ms).toISOString().slice(0, 16).replace("T", " ")} UTC` : "Time not known")

/** What it is, in one line. */
export function recordingText(r: RecordingEntry): string {
  return [
    r.freq_hz ? `${(r.freq_hz / 1e6).toFixed(3)} MHz` : "",
    r.mode ?? "",
    RECORDING_KINDS[r.kind],
    r.seconds > 0 ? lengthText(r.seconds) : "",
    r.from,
  ]
    .filter(Boolean)
    .join(" · ")
}

/** Those that have every word that was typed, in any of their texts. */
export function filterRecordings(all: RecordingEntry[], typed: string): RecordingEntry[] {
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean)
  if (!words.length) return all
  return all.filter((r) => {
    const text = [fileName(r.file), r.call, r.note, recordingText(r), startText(r.start_ms)].join(" ").toLowerCase()
    return words.every((w) => text.includes(w))
  })
}
