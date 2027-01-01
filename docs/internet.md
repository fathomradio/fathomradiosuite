# What uses the internet

Everything the suite needs to receive, decode, send, log and show a map is on the computer. Each feature below is off until the operator turns it on, and each says so where it is turned on. A feature that is not listed here asks nothing on the internet. A browser that opens a page of an app gets it from this computer or the station's own network.

| App | Feature | Whom it asks | What it tells them |
| --- | --- | --- | --- |
| FathomLogger | Sending contacts and fetching confirmations | LoTW, QRZ, Club Log, eQSL, HRDLOG, each by itself | Your account and the contacts you send |
| FathomLogger | Callsign lookup | QRZ, HamQTH, Callook | The call you look up, and your account where one is needed |
| FathomLogger | Lists: users of LoTW, eQSL and Club Log, parks, summits, US and Canadian calls, ZIP code areas | ARRL, eQSL, Club Log, POTA, SOTA, the FCC, the Canadian government, the US Census Bureau | Nothing about you |
| FathomLogger | Stations at parks | POTA | Nothing about you |
| FathomLogger | Stations in WWFF areas | WWFF | Nothing about you |
| FathomLogger | Who heard you | PSK Reporter | The call you ask for |
| FathomLogger | What is heard around you | PSK Reporter | Your grid square, four characters |
| FathomLogger | DX cluster | The cluster you enter | Your call, and the spots you send |
| FathomLogger | Alerts on a phone | Pushover or ntfy | The words of the alert |
| FathomLogger | Live contest score | Contest Online ScoreBoard | Your account, and the score, categories and place of your entry |
| FathomLogger | Space weather, aurora, highest usable frequency and the picture of the sun | NOAA | Nothing about you |
| FathomLogger | US weather radar | NOAA's public store at Amazon | Nothing about you |
| FathomLogger | Street map, and areas of it kept for use offline | OpenFreeMap | Which part of the map you look at or keep |
| FathomLogger | New versions | fathomradio.com, and GitHub for a version you download | Nothing about you |
| FathomSatellite, its local app | Orbital elements and transmitters | CelesTrak, AMSAT, SatNOGS, or an address you add | Your account where one is needed |
| FathomSatellite, its local app | Announcements on a phone | The address you enter | The words of the announcement |
| FathomSatellite, its local app | New versions | GitHub | Nothing about you |
| FathomCW | Reports of what was heard | PSK Reporter | Your call and grid, and the stations heard |
| FathomCW | New versions | fathomradio.com, and GitHub for a version you download | Nothing about you |
| FathomDigital | Winlink messages | The Winlink servers | Your call, proof that you know your password, and the messages you wrote |
| FathomDigital | New versions | fathomradio.com, and GitHub for a version you download | Nothing about you |

FathomModem, FathomSDR and the station ask nothing on the internet. Audio, decoder copies and other devices are held to this computer and private networks. A [private network tool](private-network.md) that the operator adds may itself use the internet.

## Without it

- FathomLogger has one switch, **Keep off the internet**, under **Settings**, **Going offline**. **Check this computer…** beside it says what is already kept here before a park or a field day. Contacts wait in the log and are sent once when the switch is off again.
- FathomSatellite has **Work offline** under **Downloads**. Passes are worked out from the elements that are kept.
- The FathomCW window has **Keep off the internet** under **Settings**, **Diagnostics**. It pauses reports to PSK Reporter and the look for new versions, the only two that need the internet. A FathomCW listener has only the first, with its own switch.
- FathomDigital goes on as before. Only the look for new versions and Winlink over the internet need it. Winlink messages can still be written, and can go by radio.
