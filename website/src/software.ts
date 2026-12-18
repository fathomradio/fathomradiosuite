export const software = [
  {
    id: 'cw', name: 'FathomCW', summary: 'Decode Morse code and follow multiple signals across a band.',
    detail: 'Read callsigns against a waterfall, listen to an individual signal, or revisit a recording to pick out a weak station.',
  },
  {
    id: 'logger', name: 'FathomLogger', summary: 'Log contacts, check for duplicates, and track awards offline.',
    detail: 'The logbook is designed around a local copy of your contacts, with ADIF exchange, contest tools, and optional online synchronization.',
  },
  {
    id: 'digital', name: 'FathomDigital', summary: 'Work digital modes and exchange messages over the air.',
    detail: 'Plans include FT8, FT4, keyboard modes, and packet radio. A completed exchange can then be passed to the logbook for review.',
  },
  {
    id: 'modem', name: 'FathomModem', summary: 'Transfer files and data over high-frequency radio links.',
    detail: 'Designed for direct connections and broadcasts to multiple receivers, with a simulator for testing transfers under different signal conditions.',
  },
  {
    id: 'sdr', name: 'FathomSDR', summary: 'Explore the spectrum with software-defined radio.',
    detail: 'The receiver workspace is planned around multiple channels from a single radio, with spectrum recording, scanning, and replay.',
  },
  {
    id: 'satellite', name: 'FathomSatellite', summary: 'Plan satellite passes and follow frequency shifts.',
    detail: 'Planned tools include a pass schedule, ground tracks, and Doppler correction previews for amateur satellites.',
  },
] as const

// Only add releases after confirming the exact URL works while signed out.
type AppId = typeof software[number]['id']
type Release = { id: AppId; version: string; tag: string }
export const releases: Release[] = []

export function releaseURL({ id, tag }: Release) {
  return 'https://github.com/fathomradio/fathom' + id + '/releases/tag/' + encodeURIComponent(tag)
}
