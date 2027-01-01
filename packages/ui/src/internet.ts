// SPDX-License-Identifier: GPL-2.0-or-later

/** The apps that have a feature here, or none. */
export type App = "FathomLogger" | "FathomSatellite" | "FathomCW" | "FathomDigital" | "FathomModem" | "FathomSDR"

export type InternetUse = { app: App; feature: string; asks: string; tells: string }

/** Every feature that uses the internet, as in docs/internet.md. A test keeps the two the same. */
export const INTERNET: readonly InternetUse[] = [
  { app: "FathomLogger", feature: "Sending contacts and fetching confirmations", asks: "LoTW, QRZ, Club Log, eQSL, HRDLOG, each by itself", tells: "Your account and the contacts you send" },
  { app: "FathomLogger", feature: "Callsign lookup", asks: "QRZ, HamQTH, Callook", tells: "The call you look up, and your account where one is needed" },
  { app: "FathomLogger", feature: "Lists: users of LoTW, eQSL and Club Log, parks, summits, US and Canadian calls, ZIP code areas", asks: "ARRL, eQSL, Club Log, POTA, SOTA, the FCC, the Canadian government, the US Census Bureau", tells: "Nothing about you" },
  { app: "FathomLogger", feature: "Stations at parks", asks: "POTA", tells: "Nothing about you" },
  { app: "FathomLogger", feature: "Stations in WWFF areas", asks: "WWFF", tells: "Nothing about you" },
  { app: "FathomLogger", feature: "Who heard you", asks: "PSK Reporter", tells: "The call you ask for" },
  { app: "FathomLogger", feature: "What is heard around you", asks: "PSK Reporter", tells: "Your grid square, four characters" },
  { app: "FathomLogger", feature: "DX cluster", asks: "The cluster you enter", tells: "Your call, and the spots you send" },
  { app: "FathomLogger", feature: "Alerts on a phone", asks: "Pushover or ntfy", tells: "The words of the alert" },
  { app: "FathomLogger", feature: "Live contest score", asks: "Contest Online ScoreBoard", tells: "Your account, and the score, categories and place of your entry" },
  { app: "FathomLogger", feature: "Space weather, aurora, highest usable frequency and the picture of the sun", asks: "NOAA", tells: "Nothing about you" },
  { app: "FathomLogger", feature: "US weather radar", asks: "NOAA's public store at Amazon", tells: "Nothing about you" },
  { app: "FathomLogger", feature: "Street map, and areas of it kept for use offline", asks: "OpenFreeMap", tells: "Which part of the map you look at or keep" },
  { app: "FathomLogger", feature: "New versions", asks: "fathomradio.com, and GitHub for a version you download", tells: "Nothing about you" },
  { app: "FathomSatellite", feature: "Orbital elements and transmitters", asks: "CelesTrak, AMSAT, SatNOGS, or an address you add", tells: "Your account where one is needed" },
  { app: "FathomSatellite", feature: "Announcements on a phone", asks: "The address you enter", tells: "The words of the announcement" },
  { app: "FathomSatellite", feature: "New versions", asks: "GitHub", tells: "Nothing about you" },
  { app: "FathomCW", feature: "Reports of what was heard", asks: "PSK Reporter", tells: "Your call and grid, and the stations heard" },
  { app: "FathomCW", feature: "New versions", asks: "fathomradio.com, and GitHub for a version you download", tells: "Nothing about you" },
  { app: "FathomDigital", feature: "Winlink messages", asks: "The Winlink servers", tells: "Your call, proof that you know your password, and the messages you wrote" },
  { app: "FathomDigital", feature: "New versions", asks: "fathomradio.com, and GitHub for a version you download", tells: "Nothing about you" },
]

export const internetUse = (app: App) => INTERNET.filter((use) => use.app === app)
