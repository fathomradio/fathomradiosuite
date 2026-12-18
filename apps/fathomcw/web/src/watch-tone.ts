/** Two short tones for a watch-list call. Quiet enough not to drown the band. */
let beepContext: AudioContext | null = null
export function beep() {
  try {
    beepContext ??= new AudioContext()
    const context = beepContext
    void context.resume()
    const gain = context.createGain()
    gain.connect(context.destination)
    gain.gain.value = 0.0001
    const start = context.currentTime + 0.01
    for (const [at, hz] of [[0, 880], [0.16, 1175]] as const) {
      const tone = context.createOscillator()
      tone.frequency.value = hz
      tone.connect(gain)
      tone.start(start + at)
      tone.stop(start + at + 0.12)
    }
    gain.gain.setValueAtTime(0.0001, start)
    gain.gain.exponentialRampToValueAtTime(0.15, start + 0.02)
    gain.gain.setValueAtTime(0.15, start + 0.26)
    gain.gain.exponentialRampToValueAtTime(0.0001, start + 0.3)
  } catch {
    // No audio output: the banner still shows.
  }
}
