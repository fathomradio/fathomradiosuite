// Live decoding off the UI thread.
//
// Audio arrives straight from the AudioWorklet over a MessagePort, so the UI
// thread never touches samples. Everything that is queued when we wake up is
// handed to the decoder as ONE batch, so a slow rescan makes us skip ahead
// instead of building an ever-growing backlog. Results go back to the UI at
// most every POST_MS (longer under the page's frame cap), with all spectrum
// columns produced since the last post.
import init, { LiveDecoder, SpectrumEngine, SpotQuality } from "./pkg/fathom_wasm.js"
import wasmUrl from "./pkg/fathom_wasm_bg.wasm?url"
import type { Analysis } from "./types"

const POST_MS = 66
/** Drop audio older than this if we ever fall that far behind. */
const MAX_BACKLOG_SECONDS = 3

export type LiveTune = {
  dialKhz: number
  pitchHz: number
  sideband: string
  dialReference: string
  /** The dial comes from CAT, so a change means the radio really moved. */
  followsRadio?: boolean
}

/**
 * "spectrum" makes waterfall columns only and never rescans, so it stays real-time.
 * "decode" runs the slow callsign rescans and reports channels + spots only.
 */
export type LiveRole = "spectrum" | "decode"

export type LiveStart = {
  kind: "start"
  role: LiveRole
  /** Brings audio, or with `native` a `NativeDecode` at a time. */
  port: MessagePort
  /** The desktop shell decodes this input. The worker then only judges the spots and paces the posts. */
  native?: boolean
  sampleRate: number
  tune: LiveTune
  sensitivity: number
  /** Impulse noise blanker: off, low, medium, high. */
  noiseBlanker?: string
  /** Decode band in audio Hz. high 0 = no upper limit. */
  band: { low: number; high: number }
  masterText: string
  copies: number
  /** Interleaved stereo I/Q from an SDR sound card; the dial is its centre. */
  iq?: boolean
  /** Read the frames as Q, I. */
  swapIq?: boolean
  /** Correct gain and phase mismatch between I and Q. */
  iqBalance?: boolean
  /** Waterfall FFT; the spectrum role only. */
  display?: LiveDisplay
  /** Passband whose peak SNR is measured; the spectrum role only. */
  snrBand?: { low: number; high: number } | null
  /** The page's frame cap in frames per second; 0 is none. */
  maxFps?: number
}
/** The waterfall's own FFT. It changes only the picture, never the decode. */
/** `nr` is display noise reduction: off, low, medium or high. */
export type LiveDisplay = { fftSize: number; window: string; rate: number; nr?: string; hideClicks?: boolean }
export type LiveDisplayMsg = { kind: "display"; display: LiveDisplay }
export type LiveTuneMsg = { kind: "tune"; tune: LiveTune }
export type LiveSensitivity = { kind: "sensitivity"; value: number }
export type LiveBand = { kind: "band"; low: number; high: number }
export type LiveBlanker = { kind: "blanker"; level: string }
/** Measure peak SNR between these audio Hz on every waterfall line; high <= low stops. */
export type LiveSnrBand = { kind: "snrBand"; low: number; high: number }
/** The page's frame cap changed: post no more often than it paints. */
export type LivePace = { kind: "pace"; maxFps: number }
export type LiveIqBalance = { kind: "iqBalance"; on: boolean }
export type LiveStop = { kind: "stop" }
export type LiveIn = LiveStart | LiveTuneMsg | LiveSensitivity | LiveBand | LiveBlanker | LiveDisplayMsg | LiveSnrBand | LivePace | LiveIqBalance | LiveStop

export type LiveUpdate = {
  kind: "update"
  role: LiveRole
  columns: Uint8Array
  bins: number
  binHz: number
  freqMinHz: number
  sampleRate: number
  dialKhz: number
  channels: Analysis["channels"]
  spots: Analysis["spots"]
  /** dBFS of byte 0 and byte 255 in `columns`. */
  dbMin: number
  dbMax: number
  /** The waterfall FFT length in use (spectrum role). */
  fftSize: number
  /** dB the grouping of FFT bins lifts the noise's median; the painter takes it off its noise estimate. */
  noiseBiasDb?: number
  /** Peak SNR in dB of each line in `columns`, when a band is set. */
  snr?: number[]
  /** RMS input level of the audio since the last post, dBFS (decode role). */
  levelDbfs?: number
  /** Image rejection measured on the uncorrected I/Q input, dB, and whether it is being corrected (decode role). */
  iq?: { rejectionDb: number | null; correcting: boolean }
}
export type LiveError = { kind: "error"; message: string }

/** What a decoder gives for a piece of audio: `LiveDecoder` here, or the desktop shell. */
type Decoded = {
  columns?: { db: number[] }[]
  channels?: Analysis["channels"]
  spots?: Analysis["spots"]
  bins?: number
  binHz?: number
  freqMinHz?: number
  sampleRate?: number
  dialKhz?: number
}
/** The shell's, which only comes when the copy changed. */
export type NativeDecode = Decoded & Pick<LiveUpdate, "levelDbfs" | "iq">

type Session = {
  role: LiveRole
  port: MessagePort
  /** None while the desktop shell decodes. */
  decoder: LiveDecoder | null
  /** The waterfall's FFT, in the spectrum role. */
  engine: SpectrumEngine | null
  display: LiveDisplay
  blanker: string
  snrBand: { low: number; high: number } | null
  snr: number[]
  quality: SpotQuality
  sampleRate: number
  iq: boolean
  swapIq: boolean
  iqBalance: boolean
  tune: LiveTune
  tuneDirty: boolean
  configuredDial: number
  queue: Float32Array[]
  queued: number
  scheduled: boolean
  // accumulated since the last post
  columns: number[][]
  spots: Analysis["spots"]
  /** Rows since the last post, all with the same byte range. */
  rows: Uint8Array[]
  latest: Omit<LiveUpdate, "kind" | "role" | "columns" | "spots"> | null
  lastPost: number
  /** RMS dBFS of the last batch (decode role). */
  level: number
  postTimer: ReturnType<typeof setTimeout> | 0
}

let ready: Promise<void> | undefined
let session: Session | null = null
/** The newest SNR band asked for. Kept outside the session, so one sent while the decoder is still loading is not lost. */
let snrBand: Session["snrBand"] = null
/** Least time between posts. A frame cap below the post rate stretches it, so a capped page also gets fewer messages to handle. */
let postMs = POST_MS

function paceFor(maxFps: number | undefined) {
  return maxFps && maxFps > 0 ? Math.max(POST_MS, 1000 / maxFps) : POST_MS
}

function boot() {
  ready ??= init({ module_or_path: wasmUrl }).then(() => undefined)
  return ready
}

self.onmessage = (event: MessageEvent<LiveIn>) => {
  const msg = event.data
  if (msg.kind === "start") void start(msg)
  else if (msg.kind === "stop") stop()
  else if (msg.kind === "tune" && session) {
    session.tune = msg.tune
    session.tuneDirty = true
  } else if (msg.kind === "sensitivity" && session) session.decoder?.set_sensitivity(msg.value)
  else if (msg.kind === "band" && session) session.decoder?.set_band(msg.low, msg.high)
  else if (msg.kind === "blanker" && session) {
    session.blanker = msg.level
    if (session.decoder) setBlanker(session.decoder, msg.level)
    if (session.engine) setBlanker(session.engine, msg.level)
  } else if (msg.kind === "display" && session?.role === "spectrum") {
    session.display = msg.display
    flushRows(session)
    session.engine?.free()
    session.engine = makeEngine(session.sampleRate, session.iq, msg.display, session.blanker, session.snrBand, session.iqBalance)
  } else if (msg.kind === "iqBalance" && session) {
    session.iqBalance = msg.on
    session.decoder?.set_iq_balance(msg.on)
    session.engine?.set_iq_balance(msg.on)
  } else if (msg.kind === "pace") {
    postMs = paceFor(msg.maxFps)
  } else if (msg.kind === "snrBand") {
    snrBand = msg.high > msg.low ? { low: msg.low, high: msg.high } : null
    if (session?.role === "spectrum") {
      session.snrBand = snrBand
      setSnrBand(session.engine, snrBand)
    }
  }
}

const DEFAULT_DISPLAY: LiveDisplay = { fftSize: 0, window: "nuttall", rate: 25 }

function makeEngine(sampleRate: number, iq: boolean, display: LiveDisplay, blanker: string, snrBand: Session["snrBand"], iqBalance: boolean) {
  const engine = new SpectrumEngine(sampleRate, iq, display.fftSize, display.window, display.rate)
  setBlanker(engine, blanker)
  engine.set_iq_balance(iqBalance)
  try {
    engine.set_noise_reduction(display.nr ?? "off")
  } catch {
    engine.set_noise_reduction("off")
  }
  engine.set_hide_clicks(display.hideClicks ?? false)
  setSnrBand(engine, snrBand)
  return engine
}

function setSnrBand(engine: SpectrumEngine | null, band: Session["snrBand"]) {
  if (band) engine?.set_snr_band(band.low, band.high)
  else engine?.set_snr_band(0, 0)
}

function setBlanker(decoder: { set_noise_blanker(level: string): void }, level: string) {
  try {
    decoder.set_noise_blanker(level)
  } catch {
    decoder.set_noise_blanker("off")
  }
}

function openDecoder(msg: LiveStart): LiveDecoder {
  const decoder = msg.iq ? LiveDecoder.iq(msg.sampleRate, msg.tune.dialKhz) : new LiveDecoder(msg.sampleRate, msg.tune.dialKhz)
  decoder.set_sensitivity(msg.sensitivity)
  setBlanker(decoder, msg.noiseBlanker ?? "off")
  decoder.set_iq_balance(Boolean(msg.iqBalance))
  decoder.set_rescan(msg.role === "decode")
  // The waterfall comes from the spectrum role's own FFT.
  decoder.set_columns(false)
  decoder.set_band(msg.band.low, msg.band.high)
  return decoder
}

async function start(msg: LiveStart) {
  stop()
  snrBand = msg.snrBand ?? null
  postMs = paceFor(msg.maxFps)
  try {
    await boot()
  } catch (err) {
    self.postMessage({ kind: "error", message: err instanceof Error ? err.message : "Decoder failed to load." })
    return
  }
  const iqBalance = Boolean(msg.iqBalance)
  const decoder = msg.native ? null : openDecoder(msg)
  const display = msg.display ?? DEFAULT_DISPLAY
  const blanker = msg.noiseBlanker ?? "off"
  const engine = msg.role === "spectrum" ? makeEngine(msg.sampleRate, Boolean(msg.iq), display, blanker, snrBand, iqBalance) : null
  const s: Session = {
    role: msg.role,
    port: msg.port,
    decoder,
    engine,
    display,
    blanker,
    snrBand,
    snr: [],
    rows: [],
    quality: new SpotQuality(msg.masterText, msg.copies, 1, 600, 0.2),
    sampleRate: msg.sampleRate,
    iq: Boolean(msg.iq),
    swapIq: Boolean(msg.swapIq),
    iqBalance,
    tune: msg.tune,
    tuneDirty: true,
    configuredDial: msg.tune.dialKhz,
    queue: [],
    queued: 0,
    scheduled: false,
    columns: [],
    spots: [],
    latest: null,
    lastPost: 0,
    level: -120,
    postTimer: 0,
  }
  session = s
  msg.port.onmessage = (e: MessageEvent<Float32Array | NativeDecode>) => {
    if (session !== s) return
    if (!(e.data instanceof Float32Array)) {
      s.level = e.data.levelDbfs ?? s.level
      take(s, e.data, e.data.iq)
      return
    }
    s.queue.push(e.data)
    s.queued += e.data.length
    if (!s.scheduled) {
      s.scheduled = true
      setTimeout(() => drain(s), 0)
    }
  }
}

function stop() {
  const s = session
  session = null
  if (!s) return
  s.port.onmessage = null
  s.port.close()
  if (s.postTimer) clearTimeout(s.postTimer)
  s.decoder?.free()
  s.engine?.free()
  s.quality.free()
}

function drain(s: Session) {
  s.scheduled = false
  if (session !== s || s.queue.length === 0) return
  // Take everything queued. If we are hopelessly behind, keep only the newest audio.
  // The decoder keeps up to 12 s of history anyway, so it may take a bigger batch.
  // I/Q posts two values per frame.
  const limit = Math.round(s.sampleRate * (s.role === "decode" ? 12 : MAX_BACKLOG_SECONDS)) * (s.iq ? 2 : 1)
  let chunks = s.queue
  let total = s.queued
  s.queue = []
  s.queued = 0
  while (total > limit && chunks.length > 1) {
    total -= chunks[0].length
    chunks = chunks.slice(1)
  }
  const batch = new Float32Array(total)
  let offset = 0
  for (const chunk of chunks) {
    batch.set(chunk, offset)
    offset += chunk.length
  }

  if (s.engine) {
    spectrumDrain(s, batch)
    return
  }
  const { decoder } = s
  if (!decoder) return
  s.level = rmsDbfs(batch)

  if (s.tuneDirty) {
    s.tuneDirty = false
    // A CAT retune moves the stations in the audio. Move the buffered audio
    // with them, or every station decodes twice for the next 12 seconds.
    if (s.tune.followsRadio && s.tune.dialKhz !== s.configuredDial) decoder.radio_moved(s.tune.dialKhz)
    s.configuredDial = s.tune.dialKhz
    try {
      decoder.configure(s.tune.dialKhz, s.tune.pitchHz, s.tune.sideband, s.tune.dialReference)
    } catch {
      // bad tune labels: keep the previous tune
    }
  }

  const update = JSON.parse(s.iq ? decoder.push_iq(batch, s.swapIq) : decoder.push(batch)) as Decoded
  take(s, update, s.iq ? iqState(decoder) : undefined)
}

/** Keep what a decoder gave for the next post. */
function take(s: Session, update: Decoded, iq: LiveUpdate["iq"]) {
  if (update.bins) {
    if (s.role === "spectrum") for (const column of update.columns ?? []) s.columns.push(column.db)
    else if (!update.spots?.length && s.latest && sameChannels(s.latest.channels, update.channels)) return
    if (update.spots && update.spots.length) s.spots.push(...update.spots)
    s.latest = {
      bins: update.bins,
      binHz: update.binHz ?? 1,
      freqMinHz: update.freqMinHz ?? 0,
      sampleRate: update.sampleRate ?? s.sampleRate,
      dialKhz: update.dialKhz ?? s.tune.dialKhz,
      channels: update.channels ?? [],
      dbMin: 0,
      dbMax: 0,
      fftSize: 0,
      levelDbfs: s.level,
      ...(iq ? { iq } : {}),
    }
    schedulePost(s)
  }
}

function iqState(decoder: LiveDecoder): NonNullable<LiveUpdate["iq"]> {
  const rejection = decoder.iq_image_rejection_db()
  return { rejectionDb: Number.isFinite(rejection) ? rejection : null, correcting: decoder.iq_balance_active() }
}

/** RMS level in dB below full scale. Silence reads -120. */
function rmsDbfs(batch: Float32Array): number {
  if (!batch.length) return -120
  let sum = 0
  for (let i = 0; i < batch.length; i += 1) sum += batch[i] * batch[i]
  const rms = Math.sqrt(sum / batch.length)
  return rms > 1e-6 ? 20 * Math.log10(rms) : -120
}

function spectrumDrain(s: Session, batch: Float32Array) {
  const engine = s.engine
  if (!engine) return
  if (s.tuneDirty) {
    s.tuneDirty = false
    // The radio moved: the next lines start from the new audio only.
    if (s.tune.followsRadio && s.tune.dialKhz !== s.configuredDial) engine.clear()
    s.configuredDial = s.tune.dialKhz
  }
  const rows = s.iq ? engine.push_iq(batch, s.swapIq) : engine.push(batch)
  const bins = engine.bins()
  const dbMin = engine.db_min()
  const dbMax = engine.db_max()
  if (s.latest && s.rows.length && (s.latest.dbMin !== dbMin || s.latest.bins !== bins)) flushRows(s)
  if (rows.length >= bins) {
    s.rows.push(rows)
    if (s.snrBand) {
      const snr = engine.snr_rows()
      // One value per line; a line without one (no band yet) reads NaN.
      const lines = rows.length / bins
      for (let i = 0; i < lines; i += 1) s.snr.push(i < snr.length ? snr[i] : Number.NaN)
    }
  }
  s.latest = {
    bins,
    binHz: engine.bin_hz(),
    freqMinHz: engine.freq_min_hz(),
    sampleRate: s.sampleRate,
    dialKhz: s.tune.dialKhz,
    channels: [],
    dbMin,
    dbMax,
    fftSize: engine.fft_size(),
    noiseBiasDb: engine.noise_bias_db(),
  }
  schedulePost(s)
}

/** Post the rows held so far now, before their byte range changes. */
function flushRows(s: Session) {
  if (!s.rows.length || !s.latest) return
  if (s.postTimer) clearTimeout(s.postTimer)
  s.postTimer = 0
  post(s)
}

function sameChannels(a: Analysis["channels"], b: Analysis["channels"] | undefined) {
  return b !== undefined && JSON.stringify(a) === JSON.stringify(b)
}

function schedulePost(s: Session) {
  if (s.postTimer) return
  const wait = Math.max(0, postMs - (performance.now() - s.lastPost))
  s.postTimer = setTimeout(() => {
    s.postTimer = 0
    if (session !== s || !s.latest) return
    post(s)
  }, wait)
}

function post(s: Session) {
  if (!s.latest) return
  s.lastPost = performance.now()
  const bins = s.latest.bins
  let flat: Uint8Array
  if (s.rows.length) {
    const total = s.rows.reduce((sum, rows) => sum + rows.length, 0)
    flat = new Uint8Array(total)
    let at = 0
    for (const rows of s.rows) {
      flat.set(rows, at)
      at += rows.length
    }
    s.rows = []
  } else {
    flat = new Uint8Array(s.columns.length * bins)
    s.columns.forEach((db, i) => {
      for (let b = 0; b < bins; b += 1) flat[i * bins + b] = db[b] ?? 0
    })
  }
  s.columns = []
  const spots = JSON.parse(s.quality.assess(JSON.stringify(s.spots), Date.now() / 1000)) as Analysis["spots"]
  s.spots = []
  const snr = s.snr.length ? s.snr : undefined
  s.snr = []
  const out: LiveUpdate = { kind: "update", role: s.role, ...s.latest, columns: flat, spots, ...(snr ? { snr } : {}) }
  self.postMessage(out, { transfer: [flat.buffer] })
}
