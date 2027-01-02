// What FathomCW shares with the other Fathom apps on this computer: the list
// of recordings, and the station that the operator picked. Only in the
// desktop app.
import type { RecordingEntry } from "@fathom/ui/recordings"

type Invoke = (command: string, args?: unknown) => Promise<unknown>
const tauriInvoke = () => (globalThis as { __TAURI__?: { core?: { invoke?: Invoke } } }).__TAURI__?.core?.invoke ?? null

const need = () => {
  const invoke = tauriInvoke()
  if (!invoke) throw new Error("Only the desktop app can do this")
  return invoke
}

/** Handed over at once, so that a long recording is never in memory twice. */
const PART_BYTES = 8 << 20

export type About = { startMs: number; seconds: number; khz: number; iq: boolean }

/** Save a recording in the download folder and put it on the list. Returns where it is. */
export async function keepRecording(name: string, blob: Blob, about: About, invoke = need()): Promise<string> {
  await invoke("recording_start", { name })
  for (let at = 0; at < blob.size; at += PART_BYTES) {
    await invoke("recording_add", new Uint8Array(await blob.slice(at, at + PART_BYTES).arrayBuffer()))
  }
  return (await invoke("recording_end", { about })) as string
}

export const readRecordings = async () => (await need()("recordings")) as RecordingEntry[]
export const forgetRecording = (id: string) => need()("recording_forget", { id })

const SOUND = /\.(wav|flac|ogg|opus|mp3)$/i
/** This window can copy it. */
export const canCopy = (r: Pick<RecordingEntry, "file">) => SOUND.test(r.file)

export async function openRecording(r: RecordingEntry): Promise<File> {
  const bytes = (await need()("recording_read", { id: r.id })) as ArrayBuffer
  return new File([bytes], r.file.split(/[/\\]/).pop() ?? "recording.wav")
}

/** Say to the other apps which station the operator picked. Nobody has to listen. */
export function sayPicked(call: string, freqHz: number) {
  void tauriInvoke()?.("station_picked", { call, freqHz: Math.round(freqHz) }).catch(() => {})
}

/** One line for the list of what happened on the station panel. */
export function tellStation(kind: string, state: string, text: string, call = "", freqHz?: number) {
  void tauriInvoke()?.("tell_station", { kind, state, text, call, freqHz: freqHz && freqHz > 0 ? Math.round(freqHz) : null }).catch(() => {})
}

export type Picked = { call: string; app: string; atMs: number }
export async function readPicked(): Promise<Picked | null> {
  try {
    return ((await tauriInvoke()?.("station_picked_elsewhere")) as Picked | null | undefined) ?? null
  } catch {
    return null
  }
}

const APPS: Record<string, string> = { fathomlogger: "FathomLogger", "fathomdigital-dial": "FathomDigital", fathomdigital: "FathomDigital", fathomsatellite: "FathomSatellite", fathomsdr: "FathomSDR" }
export const appName = (id: string) => APPS[id] ?? id
