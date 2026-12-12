// The status line under the toolbar: a running receiver summary, with short
// messages (tuned, copied, no radio) shown over it for a few seconds.

/** How long a message stays over the receiver summary. */
export const STATUS_HOLD_MS = 5000

/** How often a listener page reads /api/health. */
export const HEALTH_POLL_MS = 3000

/** Longest wait between tries to reach a listener that went away. */
export const LISTENER_RETRY_MAX_MS = 15_000

/** The listener's source name in plain words, with its sample rate when known. */
export function describeSource(source: string, sampleRate?: number): string {
  const name =
    source === "stdin pcm"
      ? "audio from stdin"
      : source === "audio input"
        ? "audio from the sound card"
        : source === "rtl_tcp"
          ? "RTL-SDR over rtl_tcp"
          : source
  if (!sampleRate || !Number.isFinite(sampleRate)) return name
  const khz = sampleRate / 1000
  return `${name}, ${Number.isInteger(khz) ? khz : khz.toFixed(1)} kHz`
}

/** Which text the status line shows: a fresh message, else the summary, else the last message. */
export function statusLine(message: string, fresh: boolean, summary: string): string {
  if (fresh && message) return message
  return summary || message
}

/**
 * The receiver summary for the mode in use. Recording mode shows the open
 * recording's line, never the listener's. Live shows `noAudio` while the
 * listener's input is stalled, in place of its last signal count.
 */
export function receiverSummary(recordingMode: boolean, recording: string, live: string, noAudio = ""): string {
  if (recordingMode) return recording
  return noAudio || live
}
