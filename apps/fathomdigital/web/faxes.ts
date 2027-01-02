// Who sends weather charts, where and when. Taken from "Worldwide Marine
// Radiofacsimile Broadcast Schedules" of the United States National Weather
// Service, 7 March 2025, for the stations it has a full schedule of. All of
// these send 120 lines a minute with an index of cooperation of 576. Schedules
// change, and the charts themselves say so.

import type { LatLon } from "@fathom/map/geo"

export const LIST_DATE = "7 March 2025"

export interface FaxStation {
  call: string
  name: string
  /** The town it is named after, or close to it. */
  place: LatLon
  /** Assigned frequencies in kilohertz, and between which times in UTC. A receiver in upper sideband is tuned 1.9 kHz lower. */
  khz: readonly (readonly [khz: number, from?: string, to?: string])[]
  /** A line for each chart: when it starts in UTC, and what it shows. */
  charts: string
}

const AUSTRALIA = `
0015 VMC/VMW Schedule Page 1 of 2
0030 VMC/VMW Schedule Page 2 of 2
0045 VMC/VMW Information Notice
0100 IPS Recommended Frequencies for VMC (Charleville)
0130 IPS recommended frequencies for VMW
0200 Australian MSLP Prog (H+36)
0245 Australian MSLP Anal (Manual)
0300 Australian 500 hPa Anal
0315 Voice Broadcast Information for VMW (Wiluna) and VMC (Charleville)
0400 Australian 500 hPa (H+24) Prog
0430 Australian MSLP 4-day forecast, Days 1 and 2
0445 Australian MSLP 4-day forecast, Days 3 and 4
0600 Asian (Part A) Gradient Level Wind Anal (Manual)
0623 Asian (Part B) Gradient Level Wind Anal (Manual)
0730 Indian Ocean MSLP Anal (Manual)
0745 Australian Wind Waves Ht(m) Prog
0800 Australian Swell Waves Ht(m) Prog (H+24)
0830 South Pacific Ocean MSLP Anal
0845 Australian MSLP Anal (Manual)
0900 Australian MSLP Prog (H+36) (Repeat)
0915 Australian MSLP 4-day forecast, Days 1 and 2 (Repeat)
0930 Australian MSLP 4-day forecast, Days 3 and 4 (Repeat)
1015 Casey Eastern and Western High Seas (H+24)
1030 S.H. 500 hPa Prog (H+48)
1045 S.H. MSLP Prog (H+48)
1100 Casey Eastern and Western High Seas (H+36)
1115 S.H. 500 hPa Anal
1130 Asian Sea Surface Temp Anal (Weekly)
1145 VMC/VMW Information Notice
1200 Australian MSLP Prog (H+36)
1215 VMC/VMW Schedule Page 1 of 2
1230 VMC/VMW Schedule Page 2 of 2
1245 Indian Ocean MSLP Prog (H+36)
1315 South Pacific Ocean Total Waves (H+48)
1330 Indian Ocean Total Waves (H+48)
1345 Pacific Ocean Sea Surface Temps (Weekly)
1400 Indian Ocean Sea Surface Temps (Weekly)
1415 Casey Eastern and Western High Seas (H+48)
1430 Australian MSLP Anal (Manual)
1500 Australian 500 hPa Anal
1515 Australian MSLP Prog (H+36)
1530 Australian MSLP 4-day forecast, Days 1 and 2
1545 Australian MSLP 4-day forecast, Days 3 and 4
1600 Australian 500 hPa (H+24) Prog
1630 IPS Recommended Frequencies for VMC (Charleville)
1700 IPS Recommended Frequencies for VMW (Wiluna)
1800 Asian (Part A) Gradient Level Wind Anal (Manual)
1823 Asian (Part B) Gradient Level Wind Anal (Manual)
1915 Indian Ocean MSLP Anal (Manual)
1930 Australian Wind Waves Ht(m) Prog
1945 Australian Swell Waves Ht(m) Prog (H+24)
2000 South Pacific Ocean MSLP Anal (Manual)
2015 Casey Eastern and Western High Seas (H+24)
2030 Australian MSLP Anal (Manual)
2215 Casey Eastern and Western High Seas (H+36)
2230 S.H. 500 hPa Prog (H+48)
2245 S.H. MSLP Prog (H+48)
2300 S.H. 500 hPa Anal
2315 Casey Eastern and Western High Seas (H+48)
2330 Australian MSLP Prog (H+36)
2345 Indian Ocean MSLP Prog (H+48)
`

export const FAX_STATIONS: readonly FaxStation[] = [
  {
    call: "JMH", name: "Tokyo", place: { lat: 35.7, lon: 139.8 },
    khz: [[3622.5], [7795], [13988.5]],
    charts: `
0000 Retransmission of 2200/0750
0020 96 h surface pressure, precip progs
0040 120 h surface pressure, precip progs
0103 Test chart
0110 Meteorological satellite picture (MSAT)
0130 Retransmission of 1019/0730
0150 Tropical cyclone forecast
0210 Sea surface current, water temperature at 100m depth
0229 Radio prediction
0240 Surface analysis
0300 Sea surface water temperature
0320 The first retransmission of 0240/1440
0340 Broadcast schedule and manual amendments
0400 Tropical cyclone forecast
0421 Ocean wave analysis
0440 Coastal wave analysis
0459 500 hPa height, temperature
0518 850 hPa height, temperature, dew point depression
0537 24 h 500 hPa height, vorticity prognosis
0548 24 h surface pressure, wind, fog, icing, sea ice prog
0610 Retransmission of 0150/1350
0630 48/72 h surface pressure, precipitation prognosis
0651 24 h wave prog (north Pacific)
0710 Meteorological satellite picture (MSAT)
0730 24 h coastal wave prog
0750 Tropical cyclone forecast
0809 36 h 500 hPa height, vorticity prognosis
0820 48 h surface pressure, wind, fog, icing, sea ice prog
0840 Surface analysis
0900 Tropical cyclone forecast
0920 The first retransmission of 0840/2040
0940 Retransmission of 0630/1950
1000 Retransmission of 0820
1019 Sea ice condition anal, 48 h & 168 h progs
1040 Retransmission of 0548/1950
1100 Retransmission of 0421/1930
1119 Retransmission of 0440/1719
1140 Retransmission of 0651/2100
1200 Retransmission of 2200/0750
1220 12/24/48/72 h ocean wave prog
1240 24 h 500hPa temperature and 700hPa dewpoint
1251 36 h 500hPa temperature and 700hPa dewpoint
1303 Test chart
1310 Meteorological satellite picture (MSAT)
1330 Retransmission of 1019/0730
1350 Tropical cyclone forecast
1440 Surface analysis
1520 The first retransmission of 0240/1440
1540 Tropical cyclone forecast
1600 Sea surface water temperature
1620 Ocean wave analysis
1640 500 hPa height, temperature
1700 850 hPa height, temperature, dew point depression
1719 Coastal wave analysis
1739 24 h 500 hPa height, vorticity prognosis
1750 Retransmission of 0150/1350
1810 36 h 500 hPa height, vorticity prognosis
1821 24 h 500 hPa temperature and 700 hPa dewpoint
1832 36 h 500 hPa temperature and 700 hPa dewpoint
1850 12/24/48/72 h ocean wave prog
1910 Meteorological satellite picture (MSAT)
1930 24 h surface pressure, wind, fog, icing, sea ice prog
1950 Tropical cyclone forecast
2010 24 h coastal wave prog
2040 Surface analysis
2100 48 h surface pressure, wind, fog, icing, sea ice prog
2120 The first retransmission of 0840/2040
2140 Tropical cyclone forecast
2200 48/72 h surface pressure, precipitation prognosis
2220 24 h ocean wave prog
2240 Retransmission of 0548/1950
2300 Retransmission of 0421/1930
2320 Retransmission of 0440/1719
2340 Retransmission of 0651/2100
`,
  },
  {
    call: "HLL2", name: "Seoul", place: { lat: 37.5, lon: 127 },
    khz: [[3585, "1200", "0000"], [5857.5], [7433.5], [9165], [13570, "0000", "1200"]],
    charts: `
0000 Special weather report
0033 Sea-shore weather observation report
0047 Fishery weather observation report
0100 Manam
0133 Lighthouse weather observation report
0147 Surface analysis far east
0200 Warning typhoon report
0214 General weather conditions report
0314 Lighthouse sign weather observation report
0333 Lighthouse weather observation report
0400 Surface analysis far Asia
0447 Surface analysis far east
0500 500 hPa upper air weather chart
0513 650 hPa upper air weather chart
0526 700 hPa upper air weather chart
0539 300 hPa upper air weather chart
0600 Special weather report
0633 Lighthouse weather observation report
0647 Fishery weather observation report
0700 12 h wave height & sea surface wind forecast
0714 24 h wave height & sea surface wind forecast
0728 36 h wave height & sea surface wind forecast
0747 Surface analysis far east
0800 Warning typhoon report
0814 General weather conditions report
0828 SST observation chart of near Korean peninsula area
0846 Main seashore weather forecast for ship route
0900 Sea forecast
0914 Lighthouse sign weather observation report
0933 Lighthouse weather observation report
0947 Weekly sea weather forecast
1047 Surface analysis far east
1200 Special weather report
1233 Sea-shore weather observation report
1247 Fishery weather observation report
1347 Surface analysis far east
1400 Warning typhoon report
1500 Special weather report
1530 SST observation chart of near Korean peninsula area
1547 Lighthouse sign weather observation report
1600 Surface analysis far Asia
1647 Surface analysis far east
1700 500 hPa upper air weather chart
1713 650 hPa upper air weather chart
1726 700 hPa upper air weather chart
1739 300 hPa upper air weather chart
1800 Special weather report
1833 Sea-shore weather observation report
1847 Fishery weather observation report
1900 12 h wave height & sea surface wind forecast
1914 24 h wave height & sea surface wind forecast
1928 36 h wave height & sea surface wind forecast
1947 Surface analysis far east
2000 Warning typhoon report
2014 General weather conditions report
2046 Main seashore weather forecast for ship route
2100 Sea forecast
2114 Lighthouse sign weather observation report
2133 Lighthouse weather observation report
2147 Weekly sea weather forecast
2233 Lighthouse weather observation report
2247 Surface analysis far east
`,
  },
  {
    call: "NOJ", name: "Kodiak", place: { lat: 57.8, lon: -152.5 },
    khz: [[2054], [4298], [8459], [12412.5]],
    charts: `
0008 96 h wave period, swell direction
0018 96 h 500 MB forecast
0340 Test pattern
0343 Sea ice analysis/rebroadcast 1057
0403 Surface analysis
0427 Rebroadcast 24 h surface forecast 2203/1017
0437 Rebroadcast 48 h surface forecast 2227/1037
0447 Rebroadcast 96 h surface forecast 2348
0456 Sea state analysis/rebroadcast
0506 GOES IR satellite image
0517 500 MB analysis
0527 Symbols and contractions/schedule
0548 Request for comments/product notice
0558 24 h 500 MB forecast
0950 Test pattern
0953 Surface analysis
1017 24 h surface forecast
1027 24 h wind/wave forecast
1037 48 h surface forecast
1047 48 h wind/wave forecast
1057 5-day sea ice forecast/rebroadcast 0343
1117 GOES IR satellite image
1128 48 h wave period, swell direction
1138 48 h 500 MB forecast
1148 Sea surface temperature analysis
1159 Cook Inlet sea ice forecast
1540 Test pattern
1543 Sea ice analysis/rebroadcast 1057
1603 Surface analysis
1627 Rebroadcast 24 h surface forecast 2203/1017
1637 Rebroadcast 48 h surface forecast 2227/1037
1647 Rebroadcast 96 h surface forecast 2348
1656 Sea state analysis/rebroadcast
1706 GOES IR satellite image
1717 500 MB analysis
1727 Symbols and contractions/schedule
1748 Request for comments/product notice
1758 24 h 500 MB forecast
1808 48 h 500 MB forecast
2150 Test pattern
2153 Surface analysis
2203 24 h surface forecast
2217 24 h wind/wave forecast
2227 48 h surface forecast
2237 48 h wind/wave forecast
2247 48 h wave period, swell direction
2257 5-day sea ice forecast/rebroadcast 0343
2307 GOES IR satellite image
2317 72 h surface forecast
2328 72 h wind/wave forecast
2338 72 h wave period, swell direction
2348 96 h surface forecast
2358 96 h wind/wave forecast
`,
  },
  {
    call: "NMC", name: "Point Reyes", place: { lat: 38.1, lon: -122.9 },
    khz: [[4346, "0140", "1608"], [8682], [12786], [17151.2], [22527, "1840", "2356"]],
    charts: `
0140 Test pattern
0143 NE Pacific GOES IR satellite image
0154 Pacific GOES IR satellite image
0205 Tropical sea state analysis
0215 Tropical 48 h surface forecast
0225 Tropical 48 h wind/wave forecast
0235 Tropical 72 h wind/wave forecast
0245 500mb analysis
0255 Sea state analysis, wind/wave analysis
0305 Prelim surface analysis (part 1 NE Pacific)
0318 Prelim surface analysis (part 2 NW Pacific)
0331 Final surface analysis (part 1 NE Pacific)
0344 Final surface analysis (part 2 NW Pacific)
0357 Cyclone danger area or high wind/waves
0408 Tropical surface analysis
0657 1953z rebroadcast (96 h 500mb)
0707 1933z rebroadcast (96 h surface)
0717 1943z rebroadcast (96 h wind/wave)
0727 2003z rebroadcast (96 h wave period)
0737 Tropical GOES IR satellite image
0748 Wind/wave analysis
0758 24 h surface forecast
0808 24 h wind/wave forecast
0818 24 h 500mb forecast
0828 48 h surface forecast
0838 48 h wind/wave forecast
0848 48 h 500mb forecast
0858 48 h wave period/swell direction
0908 Pacific GOES IR satellite image
0919 Surface analysis (part 1 NE Pacific)
0932 Surface analysis (part 2 NW Pacific)
0945 Tropical surface analysis
0959 Tropical 24 h wind/wave forecast
1009 Cyclone danger area or high wind/waves
1120 Test pattern
1124 Broadcast schedule (part 1)
1135 Broadcast schedule (part 2)
1146 Request for comments
1157 Product notice bulletin
1208 Tropical 48 h wind/wave forecast
1218 Tropical 72 h wind/wave forecast
1228 Tropical 48 h wave period/swell dir
1400 Test pattern
1403 NE Pacific GOES IR satellite image
1414 Pacific GOES IR satellite image
1425 Tropical sea state analysis
1435 Tropical 48 h surface forecast
1445 500mb analysis
1455 Sea state analysis, wind/wave analysis
1505 Prelim surface analysis (part 1 NE Pacific)
1518 Prelim surface analysis (part 2 NW Pacific)
1531 Final surface analysis (part 1 NE Pacific)
1544 Final surface analysis (part 2 NW Pacific)
1557 Cyclone danger area or high wind/waves
1608 Tropical surface analysis
1822 24 h surface forecast
1832 24 h wind/wave forecast
1842 24 h 500mb forecast
1852 SST analysis
1902 SST analysis
1913 Tropical GOES IR satellite image
1923 Wind/wave analysis
1933 96 h surface forecast
1943 96 h wind/wave forecast
1953 96 h 500mb forecast
2003 96 h wave period/swell direction
2013 48 h surface forecast
2023 48 h wind/wave forecast
2033 48 h 500mb forecast
2043 48 h wave period/swell direction
2053 72 h surface forecast
2103 72 h wind/wave forecast
2113 Pacific GOES IR satellite image
2124 Surface analysis (part 1 NE Pacific)
2137 Surface analysis (part 2 NW Pacific)
2150 Tropical surface analysis
2204 Tropical 24 h wind/wave forecast
2214 Cyclone danger area or high wind/waves
2320 Test pattern
2324 Broadcast schedule (part 1)
2335 Broadcast schedule (part 2)
2346 Tropical 48 h wave period/swell dir
2356 Tropical 72 h wave period/swell dir
`,
  },
  {
    call: "NMG", name: "New Orleans", place: { lat: 29.9, lon: -90.1 },
    khz: [[4317.9], [8503.9], [12789.9], [17146.4, "1200", "2045"]],
    charts: `
0000 Test pattern
0005 U.S./tropical surface analysis (W half)
0020 Tropical surface analysis (E half)
0035 Rebroadcast of 1925/0725 (24 h wind/wave)
0045 Rebroadcast of 1950/0750 (48 h wind/wave)
0055 Rebroadcast of 2015/0815 (72 h wind/wave)
0105 Rebroadcast of 1855/0655 (24 h surface)
0115 Rebroadcast of 1905/0705 (48 h surface)
0125 Rebroadcast of 1915/0715 (72 h surface)
0135 Cyclone danger area or 48 h high wind/waves
0150 Rebroadcast of 0825 (72 h wave pd/swell)
0200 GOES IR tropical satellite image
0215 Sea state analysis
0225 Request for comments/product notice
0245 High seas forecast (in English)
0600 Test pattern
0605 U.S./tropical surface analysis (W half)
0620 Tropical surface analysis (E half)
0635 48 h wave period/swell direction
0645 Rebroadcast of 0215/1415 (sea state anal')
0655 24 h surface forecast
0705 48 h surface forecast
0715 72 h surface forecast
0725 24 h wind/wave forecast
0735 Cyclone danger area or 48 h high wind/waves
0750 48 h wind/wave forecast
0800 GOES IR tropical satellite image
0815 72 h wind/wave forecast
0825 72 h wave period/swell direction
0835 Rebroadcast of 0215 (sea state analysis)
0845 High seas forecast (in English)
1200 Test pattern
1205 U.S./tropical surface analysis (W half)
1220 Tropical surface analysis (E half)
1235 Rebroadcast of 1925/0725 (24 h wind/wave)
1245 Rebroadcast of 1950/0750 (48 h wind/wave)
1255 Rebroadcast of 2015/0815 (72 h wind/wave)
1305 Rebroadcast of 1855/0655 (24 h surface)
1315 Rebroadcast of 1905/0705 (48 h surface)
1325 Rebroadcast of 1915/0715 (72 h surface)
1335 Cyclone danger area or 48 h high wind/waves
1400 GOES IR tropical satellite image
1415 Sea state analysis
1425 Request for comments/product notice
1445 High seas forecast (in English)
1800 Test pattern
1805 U.S./tropical surface analysis (W half)
1820 Tropical surface analysis (E half)
1835 48 h wave period/swell direction
1845 Rebroadcast of 0215/1415 (sea state anal')
1855 24 h surface forecast
1905 48 h surface forecast
1915 72 h surface forecast
1925 24 h wind/wave forecast
1935 Cyclone danger area or 48 h high wind/waves
1950 48 h wind/wave forecast
2000 GOES IR tropical satellite image
2015 72 h wind/wave forecast
2025 Broadcast schedule
2045 High seas forecast (in English)
`,
  },
  {
    call: "NMF", name: "Boston", place: { lat: 42.1, lon: -70.7 },
    khz: [[4235, "0230", "1039"], [6340.5], [9110], [12750, "1400", "2239"]],
    charts: `
0230 Test pattern
0233 Preliminary surface analysis
0243 Broadcast schedule (part 1)
0254 Broadcast schedule (part 2)
0305 Request for comments
0315 Wind/wave analysis
0325 Surface analysis (part 1 NE Atlantic)
0338 Surface analysis (part 2 NW Atlantic)
0351 Satellite image
0402 (Rebroadcast of 0325/1525 NE Atlantic)
0415 (Rebroadcast of 0338/1538 NW Atlantic)
0428 500mb analysis
0438 Ice chart (rebroadcast)
0452 Cyclone danger area or high wind/waves
0745 Test pattern
0755 Preliminary surface analysis
0805 24 h surface forecast
0815 24 h wind/wave forecast
0825 24 h 500mb forecast
0835 36 h 500mb forecast
0845 48 h surface forecast
0855 48 h wind/wave forecast
0905 48 h 500mb forecast
0915 48 h wave period forecast
0925 Surface analysis (part 1 NE Atlantic)
0938 Surface analysis (part 2 NW Atlantic)
0951 Satellite image
1002 (Rebroadcast of 0925/2125 NE Atlantic)
1015 (Rebroadcast of 0938/2138 NW Atlantic)
1028 Cyclone danger area or high wind/waves
1039 Rebroadcast/N American Ice Service Chart
1400 Test pattern
1405 Broadcast schedule (part 1)
1420 Broadcast schedule (part 2)
1433 Request for comments
1443 Product notice bulletin
1453 Preliminary surface analysis
1503 Satellite image
1515 Wind/wave analysis
1525 Surface analysis (part 1 NE Atlantic)
1538 Surface analysis (part 2 NW Atlantic)
1600 Ice chart (rebroadcast)
1720 Test pattern
1723 (Rebroadcast of 0325/1525 NE Atlantic)
1736 (Rebroadcast of 0338/1538 NW Atlantic)
1749 500mb analysis
1759 Sea state analysis
1810 24 h surface forecast
1824 Cyclone danger area or high wind/waves
1835 24 h wind/wave forecast
1855 24 h 500mb forecast
1905 36 h 500mb forecast
1915 96 h surface forecast
1925 96 h wind/wave forecast
1935 96 h 500mb forecast
1945 96 h wave period forecast
1955 48 h surface forecast
2005 48 h wind/wave forecast
2015 48 h 500mb forecast
2025 48 h wave period forecast
2035 Preliminary surface analysis
2045 72 h surface forecast
2055 72 h wind/wave forecast
2105 72 h 500mb forecast
2115 72 h wave period forecast
2125 Surface analysis (part 1 NE Atlantic)
2138 Surface analysis (part 2 NW Atlantic)
2151 Satellite image
2202 (Rebroadcast of 0925/2125 NE Atlantic)
2215 (Rebroadcast of 0938/2138 NW Atlantic)
2228 Cyclone danger area or high wind/waves
2239 Rebroadcast/N American Ice Service Chart
`,
  },
  {
    call: "VMC", name: "Charleville", place: { lat: -26.4, lon: 146.3 },
    khz: [[2628, "0900", "1900"], [5100], [11030], [13920], [20469, "1900", "0900"]],
    charts: AUSTRALIA,
  },
  {
    call: "VMW", name: "Wiluna", place: { lat: -26.6, lon: 120.2 },
    khz: [[5755, "1100", "2100"], [7535], [10555], [15615], [18060, "2100", "1100"]],
    charts: AUSTRALIA,
  },
  {
    call: "KVM70", name: "Honolulu", place: { lat: 21.4, lon: -158 },
    khz: [[9982.5, "0519", "1556"], [11090], [16135, "1719", "0356"]],
    charts: `
0014 Surface analysis
0034 East Pacific GOES IR satellite image
0048 SW Pacific GOES IR satellite image
0100 Schedule part I
0120 Schedule part II
0140 Symbols or product notice bulletin
0200 24 h tropical surface forecast
0210 48 h tropical surface forecast
0220 72 h tropical surface forecast
0230 48/72 h tropical wave period,swell dir
0240 Tropical sea state analysis
0250 Rebroadcast 24 h tropical wind/wave forecasts
0300 48 h tropical wind/wave forecast
0310 72 h tropical wind/wave forecast
0320 Rebroadcast/sea state analysis
0330 Surface analysis (part 1 NE Pacific)
0343 Surface analysis (part 2 NW Pacific)
0356 Tropical surface analysis
0519 Test pattern
0535 Cyclone danger area
0555 Streamline analysis
0615 Surface analysis
0635 East Pacific GOES IR satellite image
0649 SW Pacific GOES IR satellite image
0701 24 h surface forecast
0714 48 h surface forecast
0727 72 h surface forecast
0740 Wind/wave analysis
0753 24 h wind/wave forecast
0806 24 h wind/wave forecast
0816 48 h surface forecast
0826 48 h wind/wave forecast
0836 48/96 h wave period,swell direction
0846 Rebroadcast/96 h surface forecast
0856 Rebroadcast/96 h wind/wave forecast
0906 Pacific GOES IR satellite image
0917 Surface analysis (part 1 NE Pacific)
0930 Surface analysis (part 2 NW Pacific)
0943 Tropical GOES IR satellite image
0954 Tropical surface analysis
1008 24 h tropical wind/wave forecast
1042 Cyclone danger area
1102 48 h wind/wave forecast
1115 72 h wind/wave forecast
1128 Sea surface temps
1141 Rebroadcast 24 h wind/wave forecasts
1154 Streamline analysis
1214 Surface analysis
1234 East Pacific GOES IR satellite image
1248 SW Pacific GOES IR satellite image
1300 Schedule part I
1320 Schedule part II
1340 Symbols or product notice bulletin
1400 24 h tropical surface forecast
1410 48 h tropical surface forecast
1420 72 h tropical surface forecast
1430 48/72 h tropical wave period,swell dir
1440 Tropical sea state analysis
1450 Rebroadcast 24 h tropical wind/wave forecasts
1500 48 h tropical wind/wave forecast
1510 72 h tropical wind/wave forecast
1520 Rebroadcast/sea state analysis
1530 Surface analysis (part 1 NE Pacific)
1543 Surface analysis (part 2 NW Pacific)
1556 Tropical surface analysis
1719 Test pattern
1735 Cyclone danger area
1755 Streamline analysis
1815 Surface analysis
1835 East Pacific GOES IR satellite image
1849 SW Pacific GOES IR satellite image
1901 24 h surface forecast
1914 48 h surface forecast
1927 72 h surface forecast
1940 Wind/wave analysis
1953 24 h wind/wave forecast
2006 24 h wind/wave forecast
2016 48 h surface forecast
2026 48 h wind/wave forecast
2036 48/96 h wave period,swell direction
2046 Rebroadcast/96 h surface forecast
2056 Rebroadcast/96 h wind/wave forecast
2106 Pacific GOES IR satellite image
2117 Surface analysis (part 1 NE Pacific)
2130 Surface analysis (part 2 NW Pacific)
2143 Tropical GOES IR satellite image
2154 Tropical surface analysis
2208 24 h tropical wind/wave forecast
2242 Cyclone danger area
2302 48 h wind/wave forecast
2315 72 h wind/wave forecast
2328 Sea surface temps
2341 Rebroadcast 24 h wind/wave forecasts
2354 Streamline analysis
`,
  },
]
