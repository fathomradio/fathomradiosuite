// The page's requests, and where they go: the desktop shell, or a made-up
// station when the page is opened in a browser.

import type { Parcel } from "./digital.ts"
import type { RecordingEntry } from "@fathom/ui/recordings"
import type { BandMarker } from "@fathom/waterfall"
import type { Known } from "./cards.ts"
import type { LogLines, RadioChoices, StationIdentity, UpdateView } from "@fathom/ui"
import type { Station } from "./stations.ts"

export interface AudioStream { name: string; from: string; rate_hz: number }
export type Source = { kind: "device"; name: string | null } | { kind: "stream"; addr: string } | { kind: "named"; name: string } | { kind: "test" } | { kind: "file"; path: string }

export type Detail = "time" | "usual" | "frequency"
export type Reading =
  | { kind: "find_psk" }
  | { kind: "find_rtty" }
  | { kind: "find_tones"; reverse: boolean }
  | { kind: "one"; mode: string; center_hz: number | null; shift_hz: number | null; reverse: boolean; /** The `at_ms` of the announcement to begin after. */ since_ms?: number }
  /** `center_hz` is where the carrier of BPSK is. */
  | { kind: "packet"; mode: string; center_hz: number | null }
  | { kind: "pages" }
  | { kind: "calls" }
  | { kind: "telemetry" }
  | { kind: "frames" }
  | { kind: "hades" }
  | { kind: "pictures" }
  /** HamDRM. */
  | { kind: "hamdrm" }
  /** The kinds of Hell. */
  | { kind: "letters"; mode: string; center_hz: number }
  /** Weather charts. A new `order` starts one that is being sent already, or without `start` ends the one under way. */
  | { kind: "fax"; order: number; start: { ioc: number; lpm: number } | null }
  /** Another place of the dial starts over. */
  | { kind: "time"; dial_hz: number | null }
  /** Speech is played on `speaker`, never on `radio`, which feeds the radio. */
  | { kind: "voice"; speaker: string | null; radio: Order["output"] | null }
  | { kind: "periods"; mode: string; depth: Depth; clock_ms: number; /** Lowest tone of the signals to look closer at. */ focus_hz: number; /** How far up to look, for a wide receiver. */ top_hz: number | null; /** Whom a message there is expected to name. The desktop app adds the operator's own call. */ expect: { other: string | null; contest: Contest | null } }
  | { kind: "broadcast"; mode: string; center_hz: number | null; reverse: boolean }

export type Updates = {
  look(): Promise<UpdateView>
  check(): Promise<UpdateView>
  set(on: boolean, test: boolean): Promise<UpdateView>
  skip(version: string): Promise<UpdateView>
  get(version: string): Promise<UpdateView>
  install(version: string): Promise<void>
  open(page: string): Promise<void>
}

/** What is exchanged in place of a report in FT8 and FT4. */
export type Contest = "grid" | "field_day" | "roundup" | "eu_vhf"

export type Depth = "fast" | "normal" | "deep"

/** How a message was read. `quality` is how clearly its tones stand out, from 0 to 1. */
export type How = { quality: number; early: boolean; subtracted: boolean; guessed: boolean; focused: boolean; assumed: boolean; combined: boolean }
/** One message of a period. `dt_s` is how much later than usual it started. */
export type Message = How & { id: number; text: string; snr_db: number; dt_s: number; freq_hz: number; /** How much its frequency rose from start to end. Only WSPR tells. */ drift_hz?: number }

export type Line = { levels: number[]; hz_per_bin: number; db_min: number; db_max: number }

export type Heard =
  | { type: "started"; source: string; rate_hz: number }
  | ({ type: "line" } & Line)
  | { type: "level"; peak_db: number; clipped: boolean }
  | { type: "signal"; id: number; mode: string; center_hz: number; width_hz: number; snr_db: number | null; reversed: boolean }
  | { type: "text"; id: number; text: string; at_ms: number }
  /** An RSID ended at `at_ms`, which is different for each. No mode: it is not read here. */
  | { type: "announced"; name: string; mode: string | null; center_hz: number; reversed: boolean; at_ms: number }
  | { type: "lost"; id: number }
  | { type: "packet"; text: string; octets: number[]; duplicate: boolean; at_ms: number }
  /** What the packet before it changed. No station: it was taken down. */
  | { type: "station"; key: string; station: Station | null }
  /** A picture in packets, again with each packet more. `number` and `started_ms` together are its own. */
  | { type: "ssdv"; number: number; started_ms: number; call: string; picture: number; width: number; height: number; packets: number; missing: number; ended: boolean; /** In base64. */ jpeg: string }
  | { type: "period"; mode: string; start_ms: number; width_hz: number; messages: Message[]; left_out: boolean; /** A first look. The whole period follows. */ early: boolean }
  /** The same `message` comes again when there is more of it. */
  | { type: "navtex"; message: number; title: string; text: string; state: "receiving" | "complete" | "incomplete"; repeat: boolean; started_ms: number }
  | { type: "page"; mode: "pocsag" | "ale-2g" | "funcube" | "ax100" | "hades"; title: string; text: string; at_ms: number }
  /** A digital picture's signal is there. About once a second. The call is empty until all of it came. */
  | { type: "digital_signal"; call: string; robustness: string; wide: boolean; points: number; snr_db: number; off_hz: number; /** The newest data was whole. */ good: boolean; audio: boolean }
  /** More of a file in it came, or nothing more comes. Only a whole one has an image in base64, a text, or why it has neither. */
  | { type: "digital_file"; file: number; name: string; parts: number; of: number | null; whole: boolean; over: boolean; at_ms: number; image: string | null; text: string | null; why: string | null }
  | { type: "digital_lost" }
  /** A slow-scan picture begins. `picture` names it. */
  | { type: "picture"; picture: number; name: string; width: number; height: number; /** Without one, its top is missing. */ header: boolean; /** How much too high it is. */ off_hz: number; started_ms: number }
  /** `rgb` is red, green and blue in base64. */
  | { type: "picture_rows"; picture: number; first: number; rgb: string }
  /** All of it once more, put straight. */
  | { type: "picture_done"; picture: number; rows: number; clock_ppm: number; off_hz: number; rgb: string }
  | { type: "picture_dropped"; picture: number }
  /** Columns of Hell, oldest first: 28 shades each from the bottom to the top, 255 the darkest, in base64. */
  | { type: "columns"; shades: string; at_ms: number }
  /** The control signals before a weather chart are heard. */
  | { type: "chart_waiting" }
  | { type: "chart"; chart: number; ioc: number; lpm: number; width: number; /** Its left edge is known. */ phased: boolean; clock_ppm: number; off_hz: number; started_ms: number }
  /** `gray` is a byte a point in base64, from black to white. */
  | { type: "chart_rows"; chart: number; first: number; gray: string }
  /** Rows after `rows` were none of it. */
  | { type: "chart_done"; chart: number; rows: number; end: "stop" | "next" | "asked" | "too_long" }
  /** A second of a time signal. Null is what is not known yet. */
  | {
      type: "time_second"; station: string; tick_db: number; /** The other station, when it is heard too. */ other_db: number | null; second: number | null; utc_ms: number | null
      /** Counted on, since the code is not clear now. */ held: boolean; /** How far this computer's clock is ahead. */ ahead_ms: number | null; ut1_tenths: number | null; summer: boolean | null; leap: boolean | null
    }
  | { type: "no_ticks" }
  /** Speech of a digital voice signal is coming in, told a few times a second. */
  | { type: "voice"; snr_db: number; /** How much too high it is. */ off_hz: number; seconds: number; started_ms: number }
  | { type: "voice_over"; seconds: number; started_ms: number; /** The sender said so. */ finished: boolean }
  /** A signal is about 62.5 Hz too high (1) or too low (-1), or no longer (0). */
  | { type: "voice_off"; way: number }
  | { type: "speaker"; name: string; why: string | null }
  /** The source has too few samples a second for this mode. */
  | { type: "no_packets"; baud: number; at_ms: number }
  | { type: "too_slow"; rate_hz: number; least_hz: number }
  | { type: "gap"; samples: number }
  | { type: "retuned" }
  | { type: "dial"; hz: number | null }
  | { type: "recording"; path: string; seconds: number; /** The disk has room for this much more, and that is not enough. */ room_s: number | null }
  | { type: "recorded"; path: string; why: string | null }
  | { type: "playing"; seconds: number; of: number }
  | { type: "played" }
  /** The source went away, and is tried again until "started" says that it is back. */
  | { type: "away"; why: string }
  | { type: "ended"; why: string | null }

export type Transfer = {
  number: number
  direction: "send" | "receive"
  peer: string
  broadcast: boolean
  name: string
  size: number | null
  done: number
  state: "calling" | "moving" | "checking" | "verified" | "unchecked" | "damaged" | "sent" | "stopped"
  why?: string
  can_resume?: boolean
  changed_ms: number
  snr_db: number | null
  retries: number
  signature: string | null
  held: boolean
  saved_to: string | null
}

export type Transfers = { call: string | null; entries: Transfer[]; problem: string | null }

export type Device = { label: string; default: boolean }

export type Turn = "next" | "even" | "odd"

export type Order = {
  text: string
  mode: string
  center_hz: number
  reverse: boolean
  /** The period of an FT8 or FT4 message. */
  turn: Turn
  /** What to add to this computer's clock for the periods. */
  clock_ms: number
  output: { kind: "default" } | { kind: "device"; name: string }
  rigctld: string | null
  /** For slow-scan pictures: red, green and blue in base64. */
  picture?: string
  /** How a digital picture is sent. `picture` is then its file. */
  parcel?: Parcel
  /** Name the mode with its RSID first. */
  announce?: boolean
  /** For digital voice: what the operator speaks into. */
  microphone?: { kind: "device"; name: string }
  max_tx_s: number
}

/** How a text of another app would be sent now, or why it cannot be. */
export type Ready = { as: Order } | { not: string }

export type Sending =
  | { type: "waiting"; text: string; starts_ms: number }
  | { type: "started"; text: string; seconds: number; through: string }
  | { type: "ended"; outcome: "sent" | "stopped" | "watchdog" | "station" | "failed"; why: string | null; keyed: boolean }

export type Macros = { station: Record<string, string>; texts: Record<string, string> }

export type MacroChange =
  | { op: "save"; name: string; text: string }
  | { op: "remove"; name: string }
  | { op: "station"; field: string; value: string }

export type Outgoing = {
  number: number
  to: string
  from: string | null
  text: string
  transmissions: number
  state: "queued" | "sending" | "sent" | "acknowledged" | "expired" | "failed"
  at_ms?: number
  why?: string
}

export type Incoming = {
  number: number
  from: string
  to: string
  text: string
  id: string | null
  first_heard_ms: number
  last_heard_ms: number
  acknowledged: number
}

export type Mail = { call: string | null; outbox: Outgoing[]; inbox: Incoming[]; problem: string | null }

export type MailAsk =
  | { op: "tnc"; addr: string | null; call: string }
  | { op: "queue"; to: string; text: string }
  | { op: "send" | "acknowledge"; number: number; path: string[] }
  | { op: "remove_sent" | "remove_received"; number: number }

/** A Winlink message in the list, without its text. */
export type WinlinkEntry = {
  number: number
  date_ms: number | null
  from: string
  to: string[]
  cc: string[]
  subject: string
  /** Bytes on the way, of one that was written here. */
  packed: number | null
  files: { name: string; size: number }[]
  at_ms?: number
  unread?: boolean
  /** It went to this station itself and to no gateway. */
  station?: string
  state: "waiting" | "delivered" | "refused" | "received"
}

export type WinlinkView = {
  /** Connections over the internet are allowed. */
  internet: boolean
  messages: WinlinkEntry[]
  /** What a session does now. */
  doing: { what: string; done: number; total: number } | null
  /** How the last one went. */
  ended: string | null
  problem: string | null
}

export type WinlinkWay = { way: "internet" } | { way: "packet"; tnc: string; port: number; to: string; via: string[] } | { way: "modem"; addr: string; to: string }

/** A callsign or a tactical address with its password, or an empty one. */
export type WinlinkAccount = { call: string; password: string }

export type WinlinkAsk =
  | { op: "look" | "stop" }
  | { op: "internet"; on: boolean }
  | { op: "write"; call: string; to: string[]; cc: string[]; subject: string; body: string; files: string[] }
  | { op: "position"; call: string; lat: number; lon: number; comment: string }
  | { op: "seen" | "again" | "remove"; number: number }
  | { op: "save"; number: number; index: number; path: string }
  /** Connects, or keys a radio. Only a press of the operator does this. The password is not saved. */
  | ({ op: "connect"; also: WinlinkAccount[]; peer: boolean } & WinlinkAccount & WinlinkWay)
  /** Answers the next station that calls, and only one. */
  | ({ op: "wait"; call: string } & WinlinkWay)

export type Ask =
  | { op: "modem"; addr: string | null }
  | { op: "send"; to: string; path: string; resumable: boolean }
  | { op: "broadcast"; path: string }
  | { op: "pause" | "resume" | "remove"; number: number }
  | { op: "save"; number: number; path: string }

/** One line of the scope. */
export type ScopeLine = {
  type: "line"
  /** Null while the source does not say where it is tuned. */
  center_hz: number | null
  width_hz: number
  /** Bytes in base64, lowest frequency first: 255 is full scale, and two are a decibel. */
  levels: string
  overloaded: boolean
  gap: boolean
}
export type ScopeSeen = ScopeLine | { type: "waiting"; why: string }

/** `keyed_by` is how the station keys, in words, and missing when it does not. */
export type Power = { percent?: number; keyed_by?: string; problem?: string }
/** The gain a sound card has itself, and its name in the mixer. */
export type InputGain = { control: string; percent: number; db: number | null }

/** The transmitter does not follow this dial. `hz` is 0 while it is not known. */
export type SecondView = { vfo: string; hz: number; mode: string; problem: string | null }

/** The radio of this computer's station. */
export type RadioView = {
  connected: boolean
  /** The dial, or 0 while it is not known. */
  hz: number
  mode: string
  /** The radio does not answer the station. */
  stale: boolean
  /** The radio's other dial, when the station reads it. */
  second: SecondView | null
  /** Why there is no radio, or why the last order was not carried out. */
  why: string | null
  /** What another app follows now, and the mode that reads it. */
  wanted: { id: string; mode: string; target: string } | null
  /** The contest the logger is in, and the exchange it sends there. */
  contest: { id: string; exchange: string } | null
  /** What changed at the station lately, newest first. */
  events: StationEvent[]
  /** The stations that the logger lists. None in an unassisted entry. */
  markers: BandMarker[]
  /** The station picked last in another Fathom app. */
  picked: { call: string; app: string; at_ms: number } | null
}

export type StationEvent = { at_ms: number; kind: string; peer: string | null; name: string }

export interface Contact {
  call: string
  hz: number
  mode: string
  utcMs: number
  note: string
  grid?: string
  /** The contest exchanges, without a report. Empty when there was none. */
  exchangeSent?: string
  exchangeRcvd?: string
}

/** A form that was read. `expected` is the sender's count of words, when it does not match. */
export type ReceivedForm = { fields: [string, string][]; message: string; words: number; expected: number | null }

export interface Backend {
  /** The page runs in a browser, with made-up signals and files. */
  preview: boolean
  /** The streams are those of other programs that have a name and audio. */
  soundDevices(): Promise<{ inputs: Device[]; outputs: Device[]; streams: AudioStream[] }>
  /** The streams of other programs that have a name and I/Q, for the scope. */
  bandStreams(): Promise<AudioStream[]>
  /** Show the band of this stream, or nothing. It tells the source nothing. */
  scope(name: string | null): Promise<void>
  onScope(show: (seen: ScopeSeen) => void): Promise<() => void>
  listen(source: Source, reading: Reading, gainDb: number, detail: Detail): Promise<void>
  /** Louder or quieter for the decoders. The level shown is that of the input. */
  inputGain(db: number): Promise<void>
  /** What the lines of the waterfall tell apart. The decoders do not go by them. */
  waterfallDetail(detail: Detail): Promise<void>
  readAs(reading: Reading): Promise<void>
  stopListening(): Promise<void>
  /** Go on listening after the window is closed. Nothing is sent meanwhile. */
  keepListening(on: boolean): Promise<void>
  /** The window was closed and the app goes on, or it is back. */
  onHidden(show: (hidden: boolean) => void): Promise<() => void>
  /** Write what is received to a WAV file from now on, at most this long. Null ends it. */
  record(path: string | null, longestS: number, dialHz?: number | null, mode?: string): Promise<void>
  /** What the Fathom apps recorded on this computer. */
  recordings(): Promise<RecordingEntry[]>
  /** Take one off that list. The file stays. */
  forgetRecording(id: string): Promise<void>
  /** Say to the other apps which station the operator picked. */
  stationPicked(call: string, freqHz: number | null, mode: string): Promise<void>
  /** Write text to a file named by `pickSave`. */
  saveText(path: string, text: string): Promise<void>
  /** The app's log for diagnosis. */
  log(): Promise<LogLines | null>
  /** Writes a problem to it that the window showed. Clean it first. */
  logNote(text: string): Promise<void>
  showDataFolder(): Promise<void>
  /** What the window shows, as a PNG. */
  windowPicture(): Promise<Blob>
  /** Write a PNG, or a JPEG whose name ends with .jpg, in base64, to a file named by `pickSave`. */
  savePicture(path: string, png: string): Promise<void>
  /** Write a PNG, in base64, into a folder, under this name or one with a number. Gives the file. */
  keepPicture(folder: string, name: string, png: string): Promise<string>
  /** Show a file that was saved in the system's own file window. */
  showFile(path: string): Promise<void>
  /** Open a contact in FathomLogger, for review there. `utcMs` is when it was. */
  draft(contact: Contact): Promise<void>
  /** Keys the radio. Only the Send and Talk buttons call it. */
  send(order: Order): Promise<void>
  /** Take texts of other apps, such as a paired device, or no more with null. Only `on`, a press of the operator, starts it. */
  takeRequests(ready: Ready | null, on: boolean): Promise<void>
  stopSending(): Promise<void>
  /** The operator said everything in digital voice. The end of the over still goes out. */
  endSpeech(): Promise<void>
  macros(change: MacroChange | null): Promise<Macros>
  fillMacro(name: string, given: Record<string, string>): Promise<string>
  /** The usual answer to a message in FT8, FT4, JS8, JT65, JT9 or JT4, or a CQ. Only text. */
  periodText(mode: string, heard: { text: string; snrDb: number } | null, contest: Contest | null, /** In place of the operator's own exchange. */ exchange?: string | null): Promise<{ to: string; text: string }>
  /** What a receiver makes of a picture through noise. Nothing is sent. */
  rehearse(mode: string, rgb: string): Promise<string>
  /** Seconds to send a digital picture of so many bytes. */
  parcelSeconds(parcel: Parcel, bytes: number): Promise<number>
  /** An ICS 213 general message as text. */
  formText(fields: Record<string, string>): Promise<string>
  /** The first ICS 213 general message in a text. */
  readForm(text: string): Promise<ReceivedForm>
  mail(ask: MailAsk): Promise<void>
  transfers(ask: Ask): Promise<void>
  winlink(ask: WinlinkAsk): Promise<void>
  /** The text of a message. */
  winlinkRead(number: number): Promise<string>
  pickFile(): Promise<string | null>
  pickSave(name: string): Promise<string | null>
  pickFolder(): Promise<string | null>
  onHeard(hear: (heard: Heard) => void): Promise<() => void>
  /** Give FT8 and FT4 messages to the station of this computer, or stop. */
  share(on: boolean): Promise<void>
  /** Why messages cannot be given, or null when they can. */
  /** Newer versions. Off until the operator turns it on, and each is installed only when they say so. */
  updates: Updates
  /** What the daily question brought. */
  onUpdates(show: (view: UpdateView) => void): Promise<() => void>
  onSharing(hear: (why: string | null) => void): Promise<() => void>
  followRadio(on: boolean): Promise<void>
  /** Tune, share and label with the radio's second dial, or the first. Nothing is sent on the second. */
  useSecondDial(on: boolean): Promise<void>
  /** The radios of this computer, and the one in use. */
  radios(): Promise<RadioChoices>
  /** What the operator wrote on the station panel. Null without a station. */
  stationIdentity(): Promise<StationIdentity | null>
  /** Ask FathomLogger who a station is. Only a press of the operator calls it. */
  lookUp(call: string): Promise<Known>
  /** Read the radio's power, or set it to so many percent. Only a press of the operator sets it. */
  radioPower(percent: number | null): Promise<Power>
  /** Read the gain of a sound input's own, or set it. Null is the default input. */
  cardGain(device: string | null, percent: number | null): Promise<InputGain>
  /** Use this radio from now on. Null is the usual station. */
  chooseRadio(name: string | null): Promise<void>
  /** Move the radio's dial. Only a press of the operator calls it. */
  tune(hz: number, mode: string | null): Promise<void>
  onRadio(show: (view: RadioView) => void): Promise<() => void>
  onSending(hear: (news: Sending) => void): Promise<() => void>
  /** The text of another app that is about to be sent. */
  onAsked(hear: (text: string) => void): Promise<() => void>
  /** Taking texts ended by itself, and why. */
  onTaking(hear: (why: string) => void): Promise<() => void>
  onMail(show: (view: Mail) => void): Promise<() => void>
  onWinlink(show: (view: WinlinkView) => void): Promise<() => void>
  onTransfers(show: (view: Transfers) => void): Promise<() => void>
}

export async function connect(): Promise<Backend> {
  if (!("__TAURI_INTERNALS__" in window)) return (await import("./preview.ts")).preview()
  const { invoke } = await import("@tauri-apps/api/core")
  const { listen } = await import("@tauri-apps/api/event")
  const dialog = await import("@tauri-apps/plugin-dialog")
  return {
    preview: false,
    soundDevices: () => invoke("sound_devices"),
    bandStreams: () => invoke("scope_streams"),
    scope: (name) => invoke("scope", { name }),
    onScope: (show) => listen<ScopeSeen>("scope", (e) => show(e.payload)),
    listen: (source, reading, gainDb, detail) => invoke("listen", { source, reading, look: { gain_db: gainDb, detail } }),
    inputGain: (db) => invoke("input_gain", { db }),
    waterfallDetail: (detail) => invoke("waterfall_detail", { detail }),
    readAs: (reading) => invoke("read_as", { reading }),
    stopListening: () => invoke("stop_listening"),
    keepListening: (on) => invoke("keep_listening", { on }),
    onHidden: (show) => listen<boolean>("hidden", (e) => show(e.payload)),
    record: (path, longestS, dialHz = null, mode = "") => invoke("record", { path, longestS, freqHz: dialHz, mode }),
    recordings: () => invoke("recordings"),
    forgetRecording: (id) => invoke("forget_recording", { id }),
    stationPicked: (call, freqHz, mode) => invoke("station_picked", { call, freqHz, mode }),
    saveText: (path, text) => invoke("save_text", { path, text }),
    log: () => invoke("log_look"),
    logNote: (text) => invoke("log_note", { text }),
    showDataFolder: () => invoke("show_data_folder"),
    windowPicture: async () => new Blob([await invoke<ArrayBuffer>("window_picture")], { type: "image/png" }),
    savePicture: (path, png) => invoke("save_picture", { path, png }),
    keepPicture: (folder, name, png) => invoke("keep_picture", { folder, name, png }),
    showFile: (path) => invoke("show_file", { path }),
    draft: (contact) => invoke("draft", { contact }),
    send: (order) => invoke("send", { order }),
    takeRequests: (ready, on) => invoke("take_requests", { ready, on }),
    stopSending: () => invoke("stop_sending"),
    endSpeech: () => invoke("end_speech"),
    macros: (change) => invoke("macros", { change }),
    fillMacro: (name, given) => invoke("fill_macro", { name, given }),
    periodText: (mode, heard, contest, exchange) => invoke("period_text", { mode, heard: heard?.text ?? null, snrDb: heard?.snrDb ?? null, contest, exchange: exchange ?? null }),
    rehearse: (mode, rgb) => invoke("rehearse", { mode, rgb }),
    parcelSeconds: (parcel, bytes) => invoke("parcel_seconds", { parcel, bytes }),
    formText: (fields) => invoke("form_text", { fields }),
    readForm: (text) => invoke("read_form", { text }),
    mail: (ask) => invoke("mail", { ask }),
    transfers: (ask) => invoke("transfers", { ask }),
    winlink: (ask) => invoke("winlink", { ask }),
    winlinkRead: (number) => invoke("winlink_read", { number }),
    async pickFile() {
      const path = await dialog.open({ multiple: false })
      return typeof path === "string" ? path : null
    },
    pickSave: (name) => dialog.save({ defaultPath: name }),
    async pickFolder() {
      const path = await dialog.open({ directory: true })
      return typeof path === "string" ? path : null
    },
    onHeard: (hear) => listen<Heard>("heard", (e) => hear(e.payload)),
    share: (on) => invoke("share", { on }),
    updates: {
      look: () => invoke("updates_look"),
      check: () => invoke("updates_check"),
      set: (on, test) => invoke("updates_set", { on, test }),
      skip: (version) => invoke("updates_skip", { version }),
      get: (version) => invoke("updates_get", { version }),
      install: (version) => invoke("updates_install", { version }),
      open: (page) => invoke("updates_open", { page }),
    },
    onUpdates: (show) => listen<UpdateView>("updates", (e) => show(e.payload)),
    onSharing: (hear) => listen<string | null>("sharing", (e) => hear(e.payload)),
    followRadio: (on) => invoke("follow_radio", { on }),
    useSecondDial: (on) => invoke("use_second_dial", { on }),
    radios: () => invoke("radios_look"),
    stationIdentity: () => invoke("station_identity"),
    lookUp: (call) => invoke("look_up", { call }),
    radioPower: (percent) => invoke("radio_power", { percent }),
    cardGain: (device, percent) => invoke("card_gain", { device, percent }),
    chooseRadio: (name) => invoke("radios_choose", { name }),
    tune: (hz, mode) => invoke("tune", { hz, mode }),
    onRadio: (show) => listen<RadioView>("radio", (e) => show(e.payload)),
    onSending: (hear) => listen<Sending>("sending", (e) => hear(e.payload)),
    onAsked: (hear) => listen<string>("asked", (e) => hear(e.payload)),
    onTaking: (hear) => listen<string>("taking", (e) => hear(e.payload)),
    onMail: (show) => listen<Mail>("mail", (e) => show(e.payload)),
    onWinlink: (show) => listen<WinlinkView>("winlink", (e) => show(e.payload)),
    onTransfers: (show) => listen<Transfers>("transfers", (e) => show(e.payload)),
  }
}
