// The flag for an entity, as the two letters a system draws as a flag. Where
// it has no such pictures, as on Windows, the letters show.

/** Entities whose name in the country file is not the name of the region. */
const NAMED: Record<string, string> = {
  AQ: "Peter 1 Island",
  AU: "Lord Howe Island, Mellish Reef, Willis Island, Macquarie Island",
  AX: "Market Reef",
  BA: "Bosnia-Herzegovina",
  BL: "Saint Barthelemy",
  BN: "Brunei Darussalam",
  BQ: "Bonaire, Saba & St. Eustatius",
  BR: "Fernando de Noronha, St. Peter & St. Paul, Trindade & Martim Vaz",
  BV: "Bouvet",
  CA: "Sable Island, St. Paul Island",
  CD: "Dem. Rep. of the Congo",
  CG: "Republic of the Congo",
  CK: "North Cook Islands, South Cook Islands",
  CL: "San Felix & San Ambrosio, Easter Island, Juan Fernandez Islands",
  CO: "San Andres & Providencia, Malpelo Island",
  CR: "Cocos Island",
  CV: "Cabo Verde",
  CZ: "Czech Republic",
  DE: "Fed. Rep. of Germany",
  EC: "Galapagos Islands",
  ES: "Balearic Islands",
  FJ: "Conway Reef, Rotuma Island",
  FR: "Corsica",
  GM: "The Gambia",
  GQ: "Annobon Island",
  GR: "Mount Athos, Dodecanese, Crete",
  GS: "South Georgia Island, South Sandwich Islands",
  HK: "Hong Kong",
  HM: "Heard Island",
  IN: "Andaman & Nicobar Is., Lakshadweep Islands",
  IO: "Chagos Islands",
  IT: "Sardinia, Sicily, African Italy",
  JP: "Minami Torishima, Ogasawara",
  KI: "Western Kiribati, Central Kiribati, Eastern Kiribati, Banaba Island",
  KP: "DPR of Korea",
  KR: "Republic of Korea",
  MM: "Myanmar",
  MO: "Macao",
  MP: "Mariana Islands",
  MU: "Agalega & St. Brandon, Rodriguez Island",
  MX: "Revillagigedo",
  MY: "West Malaysia, East Malaysia",
  NC: "Chesterfield Islands",
  NZ: "Chatham Islands, Kermadec Islands, N.Z. Subantarctic Is.",
  PF: "Austral Islands, Marquesas Islands",
  PN: "Ducie Island",
  PS: "Palestine",
  PT: "Madeira Islands, Azores",
  RE: "Reunion Island",
  RU: "European Russia, Asiatic Russia, Kaliningrad, Franz Josef Land",
  SB: "Temotu Province",
  SH: "Tristan da Cunha & Gough Islands",
  SJ: "Svalbard, Jan Mayen, Bear Island",
  SK: "Slovak Republic",
  SS: "Republic of South Sudan",
  SZ: "Kingdom of Eswatini",
  TF: "Glorioso Islands, Juan de Nova & Europa, Tromelin Island, Crozet Island, Kerguelen Islands, Amsterdam & St. Paul Is.",
  TK: "Tokelau Islands",
  TR: "Asiatic Turkey, European Turkey",
  UM: "Baker & Howland Islands, Johnston Island, Midway Island, Palmyra & Jarvis Islands, Kure Island, Wake Island, Navassa Island",
  UN: "United Nations HQ, ITU HQ, Vienna Intl Ctr",
  US: "Alaska, Hawaii, Guantanamo Bay",
  AS: "Swains Island",
  PR: "Desecheo Island",
  VC: "St. Vincent",
  VE: "Aves Island",
  WF: "Wallis & Futuna Islands",
  XK: "Republic of Kosovo",
  ZA: "Pr. Edward & Marion Is.",
}

/** Parts of the United Kingdom with a picture of their own. */
const PARTS: Record<string, string> = { England: "gbeng", Scotland: "gbsct", Wales: "gbwls", "Shetland Islands": "gbsct", "Northern Ireland": "GB", "UK Base Areas on Cyprus": "GB" }

/** Codes no longer in use, which share a name with one that is. */
const OLD = ["AN", "BU", "CS", "DD", "FX", "NH", "RH", "SU", "TP", "VD", "YD", "YU", "ZR"]

const plain = (name: string) =>
  name.normalize("NFD").toLowerCase().replace(/&/g, "and").replace(/\bst\.? /g, "saint ").replace(/\bislands?\b/g, "").replace(/[^a-z]/g, "")

const picture = (code: string) =>
  code.length === 2
    ? String.fromCodePoint(...[...code].map((c) => 0x1f1a5 + c.charCodeAt(0)))
    : String.fromCodePoint(0x1f3f4, ...[...code].map((c) => 0xe0000 + c.charCodeAt(0)), 0xe007f)

let known: Map<string, string> | null = null

function regions(): Map<string, string> {
  if (known) return known
  known = new Map()
  const names = new Intl.DisplayNames("en", { type: "region", fallback: "none" })
  const letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
  for (const a of letters)
    for (const b of letters) {
      const name = OLD.includes(a + b) ? undefined : names.of(a + b)
      if (name && !known.has(plain(name))) known.set(plain(name), a + b)
    }
  for (const [code, list] of Object.entries(NAMED)) for (const name of list.split(", ")) known.set(plain(name), code)
  for (const [name, code] of Object.entries(PARTS)) known.set(plain(name), code)
  return known
}

/** The flag for an entity by its name in the country file, or empty. A disputed place has none. */
export function flagOf(entity: string): string {
  const code = regions().get(plain(entity))
  return code ? picture(code) : ""
}
