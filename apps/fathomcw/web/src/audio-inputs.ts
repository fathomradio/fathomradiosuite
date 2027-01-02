/** Browser choice remembered across reloads. Empty means the default input. */
export const AUDIO_INPUT_KEY = "fathom.audioInput"

export interface AudioInput {
  deviceId: string
  label: string
}

/**
 * Constraints for a CW capture. Browser echo cancellation, noise suppression,
 * and auto gain squash dits, so they stay off. `deviceId` empty is the default.
 */
export function micConstraints(deviceId: string, sampleRate?: number, stereo = false): MediaTrackConstraints {
  const audio: MediaTrackConstraints = {
    echoCancellation: false,
    noiseSuppression: false,
    autoGainControl: false,
  }
  // I/Q needs both channels of the card. Browsers mix to mono unless asked.
  if (stereo) audio.channelCount = { ideal: 2 }
  if (deviceId) audio.deviceId = { exact: deviceId }
  if (sampleRate && sampleRate > 0) audio.sampleRate = { ideal: sampleRate }
  return audio
}

/**
 * Keep a saved device only while it is still plugged in.
 * Before the page may use the microphone, browsers list inputs with a blank id,
 * so an unreadable list does not count as "the device is gone".
 */
export function rememberedDevice(saved: string | null, devices: AudioInput[]): string {
  const listed = devices.some((device) => device.deviceId)
  if (!listed) return saved ?? ""
  if (saved && devices.some((device) => device.deviceId === saved)) return saved
  return ""
}

/**
 * The input we were using is back. An empty id is the default, which is back
 * once any real input is listed. A blank id (permission not granted yet) does not count.
 */
export function deviceCameBack(wantedId: string, devices: AudioInput[]): boolean {
  const listed = devices.filter((device) => device.deviceId)
  if (!listed.length) return false
  if (!wantedId) return true
  return listed.some((device) => device.deviceId === wantedId)
}

/** Labels are blank until the page has been allowed to use the microphone. */
export function deviceLabel(device: AudioInput, index: number): string {
  const label = device.label.trim()
  if (label) return label
  return `Input ${index + 1}`
}
