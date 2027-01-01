export const software = [
  {
    id: 'cw', name: 'FathomCW', summary: 'Decode Morse code and follow multiple signals across a band.',
    detail: 'Identify callsigns on the waterfall display, listen to an individual signal, or revisit a recording to pick out a weak station.',
  },
  {
    id: 'logger', name: 'FathomLogger', summary: 'Log contacts, check for duplicates, and track awards offline.',
    detail: 'Keep contacts on your device, import and export ADIF files, score contests, and sync logs when you choose.',
  },
  {
    id: 'digital', name: 'FathomDigital', summary: 'Work digital modes and exchange messages over the air.',
    detail: 'Decode and send FT8, FT4, RTTY, and PSK, and follow packet radio and APRS. A completed contact can be passed to the logbook for review.',
  },
  {
    id: 'modem', name: 'FathomModem', summary: 'Transfer files and data over high-frequency radio links.',
    detail: 'Designed for direct connections and broadcasts to multiple receivers, with a simulator for testing transfers under different signal conditions.',
  },
  {
    id: 'sdr', name: 'FathomSDR', summary: 'Explore the spectrum with software-defined radio.',
    detail: 'Listen to several channels at once from a USB receiver, an I/Q recording, or a sound input. Record, scan, and replay the spectrum. USB receivers are supported but not yet tested on real hardware.',
  },
  {
    id: 'satellite', name: 'FathomSatellite', summary: 'Plan satellite passes and follow frequency shifts.',
    detail: 'Predict passes, see the ground track, and check how the received frequency shifts. Track a pass with a connected receiver and antenna. FathomSatellite never transmits.',
  },
] as const

// Only add releases after confirming the exact URL works while signed out.
type AppId = typeof software[number]['id']
type Release = { id: AppId; version: string; tag: string }
export const releases: Release[] = []

export function releaseURL({ id, tag }: Release) {
  return 'https://github.com/fathomradio/fathom' + id + '/releases/tag/' + encodeURIComponent(tag)
}
