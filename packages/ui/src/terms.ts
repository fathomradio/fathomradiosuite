// SPDX-License-Identifier: GPL-2.0-or-later

/**
 * Radio words that the apps use without explaining them each time. The Help of
 * every app lists them all, because one app hands over to another. No DOM here.
 */
export const TERMS: readonly (readonly [word: string, means: string])[] = [
  ["ADIF", "The file format that logging programs use to exchange contacts."],
  ["AFC", "Automatic frequency control. The decoder follows a signal that drifts."],
  ["AGC", "Automatic gain control. It evens out loud and weak signals."],
  ["AOS and LOS", "Acquisition and loss of signal: when a satellite rises above your horizon and when it sets."],
  ["APRS", "Short packet messages that carry positions, weather and text."],
  ["Audio frequency", "Where a signal lies within the sound of the receiver, for example 1500 Hz. The dial frequency plus this is the frequency on the air."],
  ["Azimuth and elevation", "The compass direction to point an antenna, and how far above the horizon."],
  ["Band", "A range of frequencies named by wavelength, such as 20 m for 14 MHz."],
  ["Beacon", "A station that sends by itself, so that others learn how far it is heard."],
  ["Cabrillo", "The file format in which a contest log is sent in."],
  ["Call or callsign", "The name of a station on the air, given by its license."],
  ["CAT", "Computer control of the radio: the program reads and sets the frequency and mode."],
  ["CQ", "A call to anyone who wants to answer."],
  ["CW", "Morse code."],
  ["dB and dBFS", "Ratios of strength. dBFS counts down from the loudest level the sound input can carry, which is 0."],
  ["Dial frequency", "The frequency that the radio shows."],
  ["Downlink and uplink", "The frequency a satellite sends on, and the one it listens on."],
  ["DT", "How many seconds a message began before or after its time. A large value means that a clock is wrong."],
  ["Dupe", "A duplicate: a station that you already worked on this band and mode."],
  ["DX", "A distant station, or one in another country."],
  ["DX cluster", "A service through which operators tell each other which stations are on the air."],
  ["DXCC", "The ARRL award for working countries and territories, which it calls entities."],
  ["Exchange", "What two stations tell each other in a contest, such as a report and a number."],
  ["FEC", "Forward error correction: extra data that repairs what noise damaged."],
  ["Grid square", "A short code for a location, such as FN31. Six characters are more exact than four."],
  ["I/Q", "A recording or stream of a whole piece of the spectrum, from which many signals can be tuned."],
  ["Macro", "A message kept under a button or key."],
  ["Mode", "The way a signal carries its content, such as CW, SSB, FM or FT8."],
  ["Multiplier", "A new place or prefix that multiplies the score of a contest."],
  ["Notch", "A filter that removes one steady tone."],
  ["Passband", "The range of frequencies that a receiver lets through."],
  ["POTA, SOTA and WWFF", "Programs for operating from parks, mountain summits and nature areas."],
  ["PTT", "Push to talk: what switches the radio from receive to transmit."],
  ["QSL", "A confirmation that a contact took place."],
  ["QSO", "A contact between two stations."],
  ["QSY", "To change frequency."],
  ["QTC", "A report of an earlier contact, passed on for points in some contests."],
  ["RIT", "Receive tuning that leaves the transmit frequency alone. Some radios call it clarifier."],
  ["RSID", "A burst of tones before a message by which other programs recognize its mode."],
  ["RST", "The signal report: readability, strength and, for CW and data, tone."],
  ["Run, and search and pounce", "Two ways to work a contest: calling CQ on one frequency, or tuning the band for others who do."],
  ["SigMF", "A file format for I/Q recordings, in a data file and a description file."],
  ["SNR", "Signal-to-noise ratio, in dB. Higher is stronger."],
  ["Split", "Sending on another frequency than the one you listen on."],
  ["Spot", "A report that a station is on the air, with its frequency."],
  ["Squelch", "Silences the output while no signal is there."],
  ["TCA", "Time of closest approach, when a satellite is nearest and usually highest."],
  ["TLE and OMM", "Orbital elements: the numbers from which the path of a satellite is worked out."],
  ["UTC", "The world time in which contacts are logged, the same everywhere."],
  ["VFO", "The tuning control of a radio. Many have two, A and B."],
  ["Waterfall", "A picture of the signals over time. Strong signals are bright."],
  ["WPM", "Words per minute, the speed of Morse code."],
  ["Zero beat", "Tuned so that your signal has the same pitch as the other station's."],
]

/** The words that hold all that is asked for, in the word or in what it means. */
export function findTerms(query: string) {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean)
  const hits = TERMS.filter(([word, means]) => words.every((w) => `${word} ${means}`.toLowerCase().includes(w)))
  // The word itself comes before others that only mention it.
  const named = (term: string) => words.some((w) => term.toLowerCase().startsWith(w))
  return [...hits.filter(([word]) => named(word)), ...hits.filter(([word]) => !named(word))]
}
