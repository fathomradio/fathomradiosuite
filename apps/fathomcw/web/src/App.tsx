import { useCallback, useEffect, useRef, useState } from "react"
import { Radio, Upload } from "lucide-react"
import { Button } from "./components/ui/button"
import { DecodeCancelled, decodeFile, isRawName, startDecoder, type DecodeUpdate } from "./decoder"
import type { LiveError, LiveIn, LiveUpdate } from "./live.worker"
import type { Analysis, Mode, Spot } from "./types"
import { hasTauri, RadioSetup, readRig, rigLabel, type RigSnapshot } from "./radio"
import { apiToken, publishTune, recordingIsIq, rfHz, spotKhz, tuneRadio, type TuneSettings } from "./tune"
import { frequencyTicks, paintPassband } from "./waterfall"
import { AUDIO_INPUT_KEY, deviceCameBack, deviceLabel, micConstraints, rememberedDevice, type AudioInput } from "./audio-inputs"
import { SETTINGS_KEY, readSettings, writeSettings } from "./ui-settings"
import { ColumnRing, absorbColumns, retuneShiftBins } from "./column-ring"
import { clearCopy, followChannels, toggleLock, type CopyEntry } from "./copy-pane"
import {
  DEFAULT_SPOT_QUERY,
  applySpotFeed,
  filterSpots,
  hideSpots,
  sortSpots,
  spotsToAdif,
  spotsToCsv,
  type SpotQuery,
  type SpotSort,
  type TrackedSpot,
} from "./spots-view"
import { WATERFALL_KEY, fractionInView, nudgeHz, offsetHzInView, readWaterfall, writeWaterfall, type WaterfallView } from "./waterfall-view"
import { markCopy, nextStation, occupiedBand, stationAt, stationMarks, type StationMark } from "./stations"
import { AudioMonitor, MONITOR_WIDTHS, readMonitor, writeMonitor, MONITOR_KEY } from "./monitor"
import { Recorder, dialFromName, formatClock, isIqWavName, recordingName } from "./recorder"
import { describeFeed, publishSpots, readSpotFeed, saveSpotCall, type SpotFeedStatus } from "./spot-feed"

function savedSettings() {
  try {
    return readSettings(localStorage.getItem(SETTINGS_KEY))
  } catch {
    return readSettings(null)
  }
}

function savedWaterfall() {
  try {
    return readWaterfall(localStorage.getItem(WATERFALL_KEY))
  } catch {
    return readWaterfall(null)
  }
}

const INPUT_FORMAT_KEY = "fathom.inputFormat"

/** Receiver audio, or stereo I/Q from an SDR sound card, and whether I and Q are swapped. */
function savedInputFormat(): { iq: boolean; swap: boolean } {
  try {
    const parsed = JSON.parse(localStorage.getItem(INPUT_FORMAT_KEY) ?? "{}") as { iq?: unknown; swap?: unknown }
    return { iq: parsed.iq === true, swap: parsed.swap === true }
  } catch {
    return { iq: false, swap: false }
  }
}

function savedMonitor() {
  try {
    return readMonitor(localStorage.getItem(MONITOR_KEY))
  } catch {
    return readMonitor(null)
  }
}

export default function App() {
  const [initialSettings] = useState(savedSettings)
  const [mode, setMode] = useState<Mode>("offline")
  const [dialKhz, setDialKhz] = useState(initialSettings.dialKhz)
  const [pitchHz, setPitchHz] = useState(initialSettings.pitchHz)
  const [sideband, setSideband] = useState(initialSettings.sideband)
  const [dialReference, setDialReference] = useState(initialSettings.dialReference)
  const [listener, setListener] = useState(false)
  const [copies, setCopies] = useState(initialSettings.copies)
  const [sensitivity, setSensitivity] = useState(1)
  const sensitivityRef = useRef(sensitivity)
  sensitivityRef.current = sensitivity
  const [masterText, setMasterText] = useState("")
  const [masterName, setMasterName] = useState("")
  const [rawRate, setRawRate] = useState(48000)
  const [analysis, setAnalysis] = useState<Analysis | null>(null)
  const [status, setStatus] = useState("Drop a recording to copy it offline.")
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)
  const [progress, setProgress] = useState(0)
  const [fileName, setFileName] = useState("")
  const [live, setLive] = useState(false)
  const [resolved, setResolved] = useState({ sideband: "cw", dial: "carrier" })
  const [inputLost, setInputLost] = useState<string | null>(null)
  const [browserDevice, setBrowserDevice] = useState(() => localStorage.getItem(AUDIO_INPUT_KEY) ?? "")
  const [browserInputs, setBrowserInputs] = useState<{ id: string; label: string }[]>([])
  const [serverDevice, setServerDevice] = useState("")
  const [serverInputs, setServerInputs] = useState<string[]>([])
  const [rig, setRig] = useState<RigSnapshot | null>(null)
  const [radioOpen, setRadioOpen] = useState(false)
  const [ritHz, setRitHz] = useState(0)
  const [waterfall, setWaterfall] = useState(savedWaterfall)
  const [copyRows, setCopyRows] = useState<CopyEntry[]>([])
  const [copyPaused, setCopyPaused] = useState(false)
  const [spotRows, setSpotRows] = useState<TrackedSpot[]>([])
  const [spotQuery, setSpotQuery] = useState<SpotQuery>(DEFAULT_SPOT_QUERY)
  const [spotTtlMin, setSpotTtlMin] = useState(30)
  const [settingsOpen, setSettingsOpen] = useState(false)
  /** The station being followed, by RF so it survives a retune. */
  const [selectedRf, setSelectedRf] = useState<number | null>(null)
  const [occupied, setOccupied] = useState<{ lowHz: number; highHz: number } | null>(null)
  const [listening, setListening] = useState(false)
  const [monitorPrefs, setMonitorPrefs] = useState(savedMonitor)
  /** Bumped when a capture starts, so the monitor effect applies to the new chain. */
  const [monitorTick, setMonitorTick] = useState(0)
  const [inputFormat, setInputFormat] = useState(savedInputFormat)
  const inputFormatRef = useRef(inputFormat)
  inputFormatRef.current = inputFormat
  const recorderRef = useRef<Recorder | null>(null)
  const [recordSeconds, setRecordSeconds] = useState<number | null>(null)
  const [spotFeed, setSpotFeed] = useState<SpotFeedStatus | null>(null)
  const [spotCall, setSpotCall] = useState("")
  const [spotCallError, setSpotCallError] = useState("")
  const shell = hasTauri()
  const catConnected = rig?.state === "connected"
  const waterfallRef = useRef<HTMLCanvasElement>(null)
  const spectrumRef = useRef<HTMLCanvasElement>(null)
  const fileRef = useRef<HTMLInputElement>(null)
  const masterRef = useRef<HTMLInputElement>(null)
  const requestRef = useRef(0)
  const tuneRef = useRef({ pitchHz, sideband, dialReference, dialKhz })
  tuneRef.current = { pitchHz, sideband, dialReference, dialKhz }
  const captureRef = useRef<LiveCapture | null>(null)
  const listenerRef = useRef(false)
  listenerRef.current = listener
  const wantLiveRef = useRef(false)
  const lostDeviceRef = useRef<string | null>(null)
  const captureGen = useRef(0)
  const reopeningRef = useRef(false)
  const browserInputsRef = useRef<{ id: string; label: string }[]>([])
  const startMicRef = useRef<(deviceId: string) => Promise<void>>(async () => {})
  const micLive = useRef(false)
  micLive.current = live
  const followServer = useRef(true)
  const ringRef = useRef(new ColumnRing())
  const freshRef = useRef<number | "all">("all")
  const viewRef = useRef(waterfall)
  viewRef.current = waterfall
  const hiddenSpots = useRef(new Set<string>())
  // What the waterfall shows: the saved view, fitted to the receiver's passband.
  const shownView: WaterfallView = { ...waterfall, band: waterfall.fit ? occupied : null }
  const viewStamp = `${waterfall.floor}|${waterfall.range}|${waterfall.palette}|${waterfall.zoom}|${waterfall.centerHz ?? ""}|${waterfall.fit ? `${occupied?.lowHz}-${occupied?.highHz}` : "all"}`
  const stampRef = useRef(viewStamp)

  function tuneFor(iq: boolean): TuneSettings {
    return {
      pitchHz,
      sideband: sideband === "auto" ? resolved.sideband : sideband,
      dialReference: dialReference === "auto" ? resolved.dial : dialReference,
      iq,
    }
  }

  // Which way RF moves as the audio offset rises. The waterfall needs it to
  // slide its history the right way after a retune.
  const rfSignRef = useRef(1)
  try {
    const probe = tuneFor(recordingIsIq(analysis))
    rfSignRef.current = rfHz(10_000_000, 1000, probe) >= rfHz(10_000_000, 0, probe) ? 1 : -1
  } catch {
    // The decoder is still loading. Keep the last answer.
  }

  const show = useCallback((next: Analysis, note: string) => {
    freshRef.current = "all"
    setAnalysis(next)
    setDialKhz(next.dialKhz || dialKhz)
    setStatus(note)
    setError("")
  }, [dialKhz])

  useEffect(() => {
    let cancelled = false
    let socket: WebSocket | null = null
    void startDecoder().catch((err: unknown) => {
      setError(err instanceof Error ? err.message : "The decoder failed to load.")
    })
    void (async () => {
      try {
        const session = await fetch("/api/session")
        if (!session.ok || cancelled) return
        const type = session.headers.get("content-type") ?? ""
        if (!type.includes("json")) return
        const body = (await session.json()) as {
          source?: string
          audioDevice?: string
          dialKhz?: number
          tune?: { pitchHz?: number; sideband?: string; dial?: string }
          tunePreference?: { pitchHz?: number; sideband?: string; dialReference?: string }
          quality?: { copies?: number }
        }
        const preference = body.tunePreference
        if (preference?.pitchHz) setPitchHz(preference.pitchHz)
        else if (body.tune?.pitchHz) setPitchHz(body.tune.pitchHz)
        if (preference?.sideband) setSideband(preference.sideband)
        else if (body.tune?.sideband) setSideband(body.tune.sideband)
        if (preference?.dialReference) setDialReference(preference.dialReference)
        else if (body.tune?.dial === "carrier" || body.tune?.dial === "suppressed") setDialReference(body.tune.dial)
        if (body.tune?.sideband) {
          setResolved((current) => ({ ...current, sideband: body.tune?.sideband || current.sideband }))
        }
        if (body.tune?.dial === "carrier" || body.tune?.dial === "suppressed") {
          setResolved((current) => ({ ...current, dial: body.tune?.dial || current.dial }))
        }
        if (body.quality?.copies) setCopies(body.quality.copies)
        if (typeof body.dialKhz === "number") setDialKhz(body.dialKhz)
        setServerDevice(body.audioDevice ?? "")
        setListener(true)
        void loadServerInputs()
        if (cancelled) return
        const proto = location.protocol === "https:" ? "wss:" : "ws:"
        socket = new WebSocket(`${proto}//${location.host}/ws`)
        socket.onmessage = (event) => {
          if (micLive.current || !followServer.current) return
          let message: LiveMessage
          try {
            message = JSON.parse(String(event.data)) as LiveMessage
          } catch {
            return
          }
          if (message.tune?.sideband || message.tune?.dial) {
            setResolved((current) => ({
              sideband: message.tune?.sideband || current.sideband,
              dial: message.tune?.dial === "carrier" || message.tune?.dial === "suppressed" ? message.tune.dial : current.dial,
            }))
          }
          if (message.type === "hello") {
            if (typeof message.dialKhz === "number") setDialKhz(message.dialKhz)
            const source = message.source ?? body.source ?? "server"
            if (source && source !== "idle") {
              setMode("live")
              setStatus(source === "audio input" || source === "rtl_tcp" || source === "stdin pcm"
                ? `Live receiver · ${source}`
                : `Receiver · ${source}`)
            }
            return
          }
          if (message.type === "analysis" && message.analysis?.spectrogram) {
            freshRef.current = "all"
            setAnalysis(message.analysis)
            setDialKhz(message.analysis.dialKhz || body.dialKhz || 0)
            setMode("live")
            setStatus(`Receiver · ${message.source ?? body.source ?? "server"}`)
            setError("")
            return
          }
          const update = message.type === "update" ? message.update : undefined
          if (!update?.bins) return
          const source = message.source ?? body.source ?? "server"
          setAnalysis((current) => {
            const bins = update.bins ?? 1
            const extra = (update.columns ?? []).flatMap((column) => column.db)
            const sameGrid = current?.spectrogram.bins === bins && current.spectrogram.binHz === (update.binHz ?? 1)
            return foldSpectrum(
              ringRef.current,
              current,
              extra,
              bins,
              update.binHz ?? 1,
              update.freqMinHz ?? 0,
              update.sampleRate ?? current?.sampleRate ?? 0,
              update.dialKhz ?? current?.dialKhz ?? 0,
              current?.spectrogram.hop ?? 0,
              update.channels ?? [],
              update.spots ?? [],
              viewRef.current,
              freshRef,
              !sameGrid,
              rfSignRef.current,
              followsRadioRef.current,
            )
          })
          if (typeof update.dialKhz === "number") setDialKhz(update.dialKhz)
          const carriers = update.channels?.length ?? 0
          const spots = update.spots?.length ?? 0
          setMode("live")
          setStatus(`Live · ${source} · ${carriers} carrier${carriers === 1 ? "" : "s"} · ${spots} spot${spots === 1 ? "" : "s"}`)
          setError("")
        }
      } catch {
        // Opened from the dev server, with no listener behind it.
      }
    })()
    return () => {
      cancelled = true
      socket?.close()
    }
  }, [])

  useEffect(() => {
    if (!listener) return
    void publishTune({ pitchHz, sideband, dialReference, iq: false })
  }, [listener, pitchHz, sideband, dialReference])

  useEffect(() => {
    try {
      const previous = readSettings(localStorage.getItem(SETTINGS_KEY))
      // While CAT is connected the dial on screen is the rig's, not this saved value.
      const savedDial = catConnected ? previous.dialKhz : dialKhz
      localStorage.setItem(
        SETTINGS_KEY,
        writeSettings({ dialKhz: savedDial, pitchHz, sideband, dialReference, copies }),
      )
    } catch {
      // Private mode can reject storage. The page still works for this visit.
    }
  }, [dialKhz, pitchHz, sideband, dialReference, copies, catConnected])

  const refreshBrowserInputs = useCallback(async (): Promise<AudioInput[]> => {
    const media = navigator.mediaDevices
    if (!media?.enumerateDevices) return []
    const found = (await media.enumerateDevices())
      .filter((device) => device.kind === "audioinput")
      .map((device) => ({ deviceId: device.deviceId, label: device.label }))
    const saved = localStorage.getItem(AUDIO_INPUT_KEY)
    const chosen = rememberedDevice(saved, found)
    const listed = found.some((device) => device.deviceId)
    const inputs = found
      .filter((device) => device.deviceId)
      .map((device, index) => ({ id: device.deviceId, label: deviceLabel(device, index) }))
    browserInputsRef.current = inputs
    setBrowserInputs(inputs)
    if (listenerRef.current) return found
    setBrowserDevice((current) => {
      if (!listed) return current || chosen
      if (lostDeviceRef.current !== null) return current
      return found.some((device) => device.deviceId === current) ? current : chosen
    })
    return found
  }, [])

  useEffect(() => {
    if (listener) return
    const media = navigator.mediaDevices
    if (!media?.addEventListener) return
    const refresh = () => {
      void (async () => {
        const found = await refreshBrowserInputs()
        const wanted = lostDeviceRef.current
        if (wanted === null || !wantLiveRef.current || reopeningRef.current) return
        if (!deviceCameBack(wanted, found)) return
        reopeningRef.current = true
        try {
          await startMicRef.current(wanted)
        } catch (err) {
          setInputLost(inputName(wanted))
          setError(err instanceof Error ? err.message : "That input did not come back.")
          setStatus("Input lost. Waiting for it to come back.")
        } finally {
          reopeningRef.current = false
        }
      })()
    }
    media.addEventListener("devicechange", refresh)
    void refreshBrowserInputs()
    return () => media.removeEventListener("devicechange", refresh)
  }, [listener, refreshBrowserInputs])

  useEffect(() => {
    if (mode === "live" && !listener) return
    stopMic()
    setLive(false)
  }, [mode, listener])

  useEffect(() => {
    if (!listener && !shell) return
    let stop = false
    let busy = false
    const tick = async () => {
      // A down radio used to block this call for seconds. Never stack those waits.
      if (busy) return
      busy = true
      try {
        const next = await readRig()
        if (stop || !next) return
        setRig(next)
        if (next.state === "connected" && typeof next.frequencyHz === "number") {
          setDialKhz(Number((next.frequencyHz / 1000).toFixed(3)))
        }
      } finally {
        busy = false
      }
    }
    void tick()
    // Read the dial often. Audio heard after a QSY is decoded against the old
    // dial until this notices the change.
    const id = window.setInterval(() => void tick(), RIG_POLL_MS)
    return () => {
      stop = true
      window.clearInterval(id)
    }
  }, [listener, shell])

  useEffect(() => {
    try {
      localStorage.setItem(WATERFALL_KEY, writeWaterfall(waterfall))
    } catch {
      // Private mode can reject storage. The view still applies this visit.
    }
  }, [waterfall])

  useEffect(() => {
    setCopyRows((previous) => followChannels(previous, analysis?.channels ?? [], copyPaused))
  }, [analysis, copyPaused])

  useEffect(() => {
    const incoming = analysis?.spots ?? []
    setSpotRows((previous) => applySpotFeed(previous, incoming, Date.now(), spotTtlMin * 60_000, hiddenSpots.current))
  }, [analysis, spotTtlMin])

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const tag = (event.target as HTMLElement | null)?.tagName
      if (tag === "INPUT" || tag === "SELECT" || tag === "TEXTAREA") return
      if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        event.preventDefault()
        stepRef.current(event.key === "ArrowUp" ? 1 : -1)
        return
      }
      if (event.key === "Escape") {
        setSelectedRf(null)
        return
      }
      if ((event.key === "l" || event.key === "L") && !event.ctrlKey && !event.metaKey && !event.altKey) {
        setListening((on) => !on)
        return
      }
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return
      event.preventDefault()
      const step = nudgeHz(event.shiftKey) * (event.key === "ArrowLeft" ? -1 : 1)
      if (catConnected) setRitHz((hz) => hz + step)
      else setDialKhz((khz) => Number((khz + step / 1000).toFixed(3)))
    }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  }, [catConnected])

  const livePending = useRef<LiveUpdate | null>(null)
  const liveFrame = useRef(0)
  useEffect(() => {
    const msg: LiveIn = { kind: "tune", tune: { dialKhz, pitchHz, sideband, dialReference, followsRadio: catConnected } }
    for (const worker of captureRef.current?.workers ?? []) worker.postMessage(msg)
  }, [dialKhz, pitchHz, sideband, dialReference, catConnected])
  // Only a real radio move slides the waterfall. A typed dial correction
  // relabels the scale and leaves the traces where they are.
  const followsRadioRef = useRef(false)
  followsRadioRef.current = catConnected || listener
  useEffect(() => {
    const msg: LiveIn = { kind: "sensitivity", value: sensitivity }
    for (const worker of captureRef.current?.workers ?? []) worker.postMessage(msg)
  }, [sensitivity])
  const liveChannels = useRef<Analysis["channels"]>([])
  const [bandLowHz, setBandLowHz] = useState(() => readBand().low)
  const [bandHighHz, setBandHighHz] = useState(() => readBand().high)
  const bandRef = useRef({ low: bandLowHz, high: bandHighHz })
  bandRef.current = { low: bandLowHz, high: bandHighHz }
  useEffect(() => {
    try {
      localStorage.setItem(BAND_KEY, JSON.stringify({ low: bandLowHz, high: bandHighHz }))
    } catch {
      // storage unavailable: the band just isn't remembered
    }
    const msg: LiveIn = { kind: "band", low: bandLowHz, high: bandHighHz }
    for (const worker of captureRef.current?.workers ?? []) worker.postMessage(msg)
  }, [bandLowHz, bandHighHz])

  const paintState = useRef({ analysis, waterfall: shownView, viewStamp })
  paintState.current = { analysis, waterfall: shownView, viewStamp }
  const paintFrame = useRef(0)
  useEffect(() => {
    return () => {
      if (paintFrame.current) window.cancelAnimationFrame(paintFrame.current)
      paintFrame.current = 0
    }
  }, [])
  useEffect(() => {
    if (paintFrame.current) return
    paintFrame.current = window.requestAnimationFrame(() => {
      paintFrame.current = 0
      const canvas = waterfallRef.current
      const spectrum = spectrumRef.current
      const latest = paintState.current
      if (!latest.analysis || !canvas || !spectrum) return
      const viewChanged = stampRef.current !== latest.viewStamp
      stampRef.current = latest.viewStamp
      const fresh = viewChanged ? "all" : freshRef.current
      paintPassband(canvas, spectrum, latest.analysis, latest.analysis.channels, latest.waterfall, fresh)
      freshRef.current = 0
    })
  }, [analysis, waterfall, viewStamp])

  // Measure the part of the spectrum the receiver fills. Only a real change
  // moves the view, so it does not twitch.
  useEffect(() => {
    if (!analysis) return
    const spec = analysis.spectrogram
    const next = occupiedBand(spec.columns, spec.bins, spec.columnCount, spec.binHz, spec.freqMinHz)
    setOccupied((current) =>
      current?.lowHz === next?.lowHz && current?.highHz === next?.highHz ? current : next,
    )
  }, [analysis])

  function watchCopy(name: string) {
    return (update: DecodeUpdate) => {
      if (update.analysis) {
      freshRef.current = "all"
      setAnalysis(update.analysis)
    }
      const fraction = update.totalSeconds > 0 ? Math.min(1, update.doneSeconds / update.totalSeconds) : 0.08
      setProgress(fraction)
      setStatus(copyStatus(name, update))
    }
  }

  async function loadServerInputs() {
    const response = await fetch("/api/devices")
    if (!response.ok) return
    const names = (await response.json()) as unknown
    if (Array.isArray(names) && names.every((name) => typeof name === "string")) setServerInputs(names)
  }

  async function takeMaster(file: File) {
    setMasterText(await file.text())
    setMasterName(file.name)
    setStatus(`Loaded ${file.name}. Calls in that list confirm after one copy.`)
  }

  async function takeFile(file: File) {
    followServer.current = false
    setMode("offline")
    const token = ++requestRef.current
    setBusy(true)
    setProgress(0.04)
    setFileName(file.name)
    setError("")
    setStatus(`Reading ${file.name}`)
    // A recording that names its dial (ours, HDSDR, SDR#) opens on that dial.
    const named = catConnected ? null : dialFromName(file.name)
    if (named !== null) setDialKhz(named)
    try {
      const next = await decodeFile(
        file,
        rawRate,
        named ?? dialKhz,
        { pitchHz, sideband, dialReference, copies, masterCopies: 1, masterText },
        watchCopy(file.name),
      )
      if (token !== requestRef.current) return
      const kind = isIqWavName(file.name) ? "I/Q WAV" : isRawName(file.name) ? "raw / IQ" : "audio"
      setProgress(1)
      show(next, `Offline · ${file.name} · ${kind} · ${next.channels.length} carriers`)
    } catch (err) {
      if (token !== requestRef.current || err instanceof DecodeCancelled) return
      setError(err instanceof Error ? err.message : "Could not decode that file.")
      setStatus("That file did not decode.")
    } finally {
      if (token === requestRef.current) setBusy(false)
    }
  }

  function inputName(deviceId: string) {
    return (
      browserInputsRef.current.find((device) => device.id === deviceId)?.label ||
      (deviceId ? "that input" : "the default microphone")
    )
  }

  function releaseCapture() {
    const current = captureRef.current
    captureRef.current = null
    if (!current) return
    for (const worker of current.workers) {
      worker.postMessage({ kind: "stop" } satisfies LiveIn)
      worker.terminate()
    }
    if (liveFrame.current) window.cancelAnimationFrame(liveFrame.current)
    liveFrame.current = 0
    livePending.current = null
    finishRecording()
    current.tap.onmessage = null
    current.tap.close()
    current.node.disconnect()
    current.monitor.dispose()
    current.source.disconnect()
    for (const track of current.stream.getTracks()) {
      track.onended = null
      track.stop()
    }
    void current.context.close()
  }

  function noteInputLost(deviceId: string) {
    lostDeviceRef.current = deviceId
    const label = inputName(deviceId)
    releaseCapture()
    setLive(false)
    setInputLost(label)
    setError("")
    setStatus(`Input lost (${label}). Waiting for it to come back.`)
  }

  function stopMic() {
    captureGen.current += 1
    wantLiveRef.current = false
    lostDeviceRef.current = null
    setInputLost(null)
    releaseCapture()
  }

  async function startMic(deviceId: string) {
    const generation = ++captureGen.current
    wantLiveRef.current = true
    releaseCapture()
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: micConstraints(deviceId, rawRate > 0 ? rawRate : undefined, inputFormatRef.current.iq),
    })
    if (generation !== captureGen.current || !wantLiveRef.current) {
      stream.getTracks().forEach((track) => track.stop())
      return
    }
    const context = new AudioContext()
    const source = context.createMediaStreamSource(stream)
    try {
      await context.audioWorklet.addModule(new URL("./mic-worklet.js", import.meta.url))
    } catch (err) {
      stream.getTracks().forEach((track) => track.stop())
      void context.close()
      throw err
    }
    if (generation !== captureGen.current || !wantLiveRef.current) {
      stream.getTracks().forEach((track) => track.stop())
      void context.close()
      return
    }
    const { iq, swap } = inputFormatRef.current
    const node = new AudioWorkletNode(context, "fathom-mic", {
      channelCount: iq ? 2 : 1,
      channelCountMode: "explicit",
      channelInterpretation: "discrete",
      processorOptions: { stereo: iq },
    })
    node.port.onmessage = (event: MessageEvent<{ kind?: string }>) => {
      if (event.data?.kind === "mono") setError("That input gave one channel. I/Q needs a stereo SDR input (left I, right Q).")
    }
    // The recorder's copy of the input. Ignored unless a recording is running.
    const tapPipe = new MessageChannel()
    node.port.postMessage({ kind: "target", port: tapPipe.port1 }, [tapPipe.port1])
    const tap = tapPipe.port2
    tap.onmessage = (event: MessageEvent<Float32Array>) => {
      const recorder = recorderRef.current
      if (!recorder) return
      if (!recorder.push(event.data)) {
        finishRecording()
        setStatus("Recording stopped at the size limit and saved.")
      }
    }
    // Two workers, each fed audio straight from the worklet:
    //  - "spectrum" makes waterfall columns and never blocks on decoding;
    //  - "decode" runs the slow callsign rescans (channels + spots).
    const { dialKhz: d, pitchHz: p, sideband: sb, dialReference: dr } = tuneRef.current
    liveChannels.current = []
    const workers = (["spectrum", "decode"] as const).map((role) => {
      const worker = new Worker(new URL("./live.worker.ts", import.meta.url), { type: "module" })
      const pipe = new MessageChannel()
      node.port.postMessage({ kind: "target", port: pipe.port1 }, [pipe.port1])
      worker.postMessage(
        {
          kind: "start",
          role,
          port: pipe.port2,
          sampleRate: context.sampleRate,
          tune: { dialKhz: d, pitchHz: p, sideband: sb, dialReference: dr },
          sensitivity: sensitivityRef.current,
          band: bandRef.current,
          masterText,
          copies,
          iq,
          swapIq: swap,
        } satisfies LiveIn,
        [pipe.port2],
      )
      worker.onmessage = onLive
      return worker
    })
    function onLive(event: MessageEvent<LiveUpdate | LiveError>) {
      if (captureRef.current?.workers !== workers) return
      const msg = event.data
      if (msg.kind === "error") {
        setError(msg.message)
        return
      }
      if (msg.role === "decode") {
        liveChannels.current = msg.channels
        // The desktop app's telnet port. Repeats are dropped in the shell.
        if (shell) void publishSpots(msg.spots)
      }
      const incoming: LiveUpdate = {
        ...msg,
        channels: liveChannels.current,
        spots: msg.role === "decode" ? msg.spots : [],
        columns: msg.role === "spectrum" ? msg.columns : new Uint8Array(0),
      }
      // Merge with anything not painted yet, then apply once per animation frame.
      const pending = livePending.current
      if (pending && (pending.bins === incoming.bins || incoming.columns.length === 0)) {
        const merged = new Uint8Array(pending.columns.length + incoming.columns.length)
        merged.set(pending.columns, 0)
        merged.set(incoming.columns, pending.columns.length)
        const grid = msg.role === "spectrum" ? incoming : pending
        livePending.current = {
          ...grid,
          channels: liveChannels.current,
          columns: merged,
          spots: [...pending.spots, ...incoming.spots],
        }
      } else livePending.current = incoming
      if (liveFrame.current) return
      liveFrame.current = window.requestAnimationFrame(() => {
        liveFrame.current = 0
        const update = livePending.current
        livePending.current = null
        if (!update) return
        setAnalysis((previous) => {
          const sameGrid = previous?.spectrogram.bins === update.bins && previous.spectrogram.binHz === update.binHz
          return foldSpectrum(
            ringRef.current,
            previous,
            update.columns,
            update.bins,
            update.binHz,
            update.freqMinHz,
            update.sampleRate,
            update.dialKhz,
            0,
            update.channels,
            update.spots,
            viewRef.current,
            freshRef,
            !sameGrid,
            rfSignRef.current,
            followsRadioRef.current,
          )
        })
      })
    }
    for (const track of stream.getTracks()) {
      track.onended = () => {
        if (generation !== captureGen.current || !wantLiveRef.current) return
        if (captureRef.current?.stream !== stream) return
        noteInputLost(deviceId)
      }
    }
    source.connect(node)
    node.connect(context.destination)
    const monitor = new AudioMonitor(context, source)
    captureRef.current = { stream, context, source, node, monitor, workers, tap, iq }
    setMonitorTick((tick) => tick + 1)
    lostDeviceRef.current = null
    setInputLost(null)
    setLive(true)
    setMode("live")
    setError("")
    const label = inputName(deviceId)
    setStatus(`Live · ${label} at ${context.sampleRate} Hz${iq ? " · I/Q" : ""}`)
    await refreshBrowserInputs()
  }
  startMicRef.current = startMic

  function startRecording() {
    const capture = captureRef.current
    if (!capture) return
    recorderRef.current = new Recorder(capture.context.sampleRate, capture.iq ? 2 : 1)
    setRecordSeconds(0)
  }

  /** Save what was recorded, if anything. Safe to call when nothing is recording. */
  function finishRecording() {
    const recorder = recorderRef.current
    recorderRef.current = null
    setRecordSeconds(null)
    if (!recorder || recorder.seconds <= 0) return
    const name = recordingName(recorder.startedAt, tuneRef.current.dialKhz, recorder.channels === 2)
    const url = URL.createObjectURL(recorder.toBlob())
    const link = document.createElement("a")
    link.href = url
    link.download = name
    link.click()
    window.setTimeout(() => URL.revokeObjectURL(url), 60_000)
    setStatus(`Saved ${name} (${formatClock(recorder.seconds)}). Open it in Offline to copy it again.`)
  }

  const recording = recordSeconds !== null
  useEffect(() => {
    if (!recording) return
    const timer = window.setInterval(() => setRecordSeconds(recorderRef.current?.seconds ?? null), 500)
    return () => window.clearInterval(timer)
  }, [recording])

  async function changeInputFormat(next: { iq: boolean; swap: boolean }) {
    setInputFormat(next)
    inputFormatRef.current = next
    try {
      localStorage.setItem(INPUT_FORMAT_KEY, JSON.stringify(next))
    } catch {
      // Storage refused: the choice still holds for this session.
    }
    if (!live && !wantLiveRef.current) return
    setError("")
    try {
      await startMic(browserDevice)
    } catch (err) {
      setError(err instanceof Error ? err.message : "That input could not be opened.")
    }
  }

  async function toggleMic() {
    if (live || inputLost) {
      stopMic()
      setLive(false)
      setStatus("Microphone stopped.")
      return
    }
    setError("")
    try {
      await startMic(browserDevice)
    } catch (err) {
      stopMic()
      setLive(false)
      setError(err instanceof Error ? err.message : "The microphone is not available.")
    }
  }

  async function pickBrowserInput(deviceId: string) {
    const previous = browserDevice
    setBrowserDevice(deviceId)
    if (deviceId) localStorage.setItem(AUDIO_INPUT_KEY, deviceId)
    else localStorage.removeItem(AUDIO_INPUT_KEY)
    if (!live && !wantLiveRef.current) return
    setError("")
    try {
      await startMic(deviceId)
    } catch (err) {
      setBrowserDevice(previous)
      if (previous) localStorage.setItem(AUDIO_INPUT_KEY, previous)
      else localStorage.removeItem(AUDIO_INPUT_KEY)
      setError(err instanceof Error ? err.message : "That input did not open.")
      try {
        await startMic(previous)
      } catch {
        if (wantLiveRef.current) noteInputLost(previous)
      }
    }
  }

  async function pickServerInput(device: string) {
    const previous = serverDevice
    setServerDevice(device)
    setError("")
    try {
      const headers: Record<string, string> = { "content-type": "application/json" }
      const token = apiToken()
      if (token) headers["x-api-token"] = token
      const response = await fetch("/api/audio/device", {
        method: "POST",
        headers,
        body: JSON.stringify({ device }),
      })
      const text = await response.text()
      if (!response.ok) throw new Error(text || "Could not switch the input.")
      const body = JSON.parse(text) as { device?: string }
      const name = body.device ?? device
      setServerDevice(name)
      setMode("live")
      setStatus(name ? `Listening on ${name}` : "Listening on the default input")
      void loadServerInputs()
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not switch the input.")
      try {
        const session = (await fetch("/api/session").then((response) => response.json())) as { audioDevice?: string }
        setServerDevice(session.audioDevice ?? previous)
      } catch {
        setServerDevice(previous)
      }
    }
  }

  const iq = recordingIsIq(analysis)
  const tune = tuneFor(iq)
  const shownDial = dialKhz + ritHz / 1000
  const ticks = analysis ? frequencyTicks({ ...analysis, dialKhz: shownDial }, tune, 6, shownView) : []
  const marks: StationMark[] = (() => {
    try {
      return stationMarks(analysis?.channels ?? [], spotRows, (offset) => rfHz(shownDial * 1000, offset, tune))
    } catch {
      return []
    }
  })()
  // Where the radio is listening: the carrier heard at the sidetone pitch.
  const tunedRf = (() => {
    if (!catConnected && !listener) return null
    try {
      return rfHz(shownDial * 1000, iq ? 0 : pitchHz, tune)
    } catch {
      return null
    }
  })()
  const focus = stationAt(marks, selectedRf) ?? stationAt(marks, tunedRf, 40)
  const focusRow = focus ? copyRows.find((row) => row.id === focus.id) : undefined
  // Listen where the followed station is in the audio, or at the pitch where a
  // click-to-tune puts it.
  const monitorHz = focus && !iq ? Math.round(focus.offsetHz) : pitchHz

  useEffect(() => {
    // I/Q is not audio: playing it through a band-pass would not sound like the station.
    captureRef.current?.monitor.set(monitorHz, monitorPrefs.widthHz, listening && live && !inputFormat.iq, monitorPrefs.volume)
  }, [monitorHz, monitorPrefs, listening, live, monitorTick, inputFormat.iq])

  useEffect(() => {
    try {
      localStorage.setItem(MONITOR_KEY, writeMonitor(monitorPrefs))
    } catch {
      // Private windows can refuse storage. The controls still work.
    }
  }, [monitorPrefs])

  useEffect(() => {
    if (!shell) return
    let stopped = false
    const poll = async () => {
      const status = await readSpotFeed()
      if (stopped || !status) return
      setSpotFeed(status)
      setSpotCall((typed) => (typed === "" ? status.call : typed))
    }
    void poll()
    const timer = window.setInterval(() => void poll(), settingsOpen ? 2000 : 10_000)
    return () => {
      stopped = true
      window.clearInterval(timer)
    }
  }, [shell, settingsOpen])

  async function applySpotCall() {
    try {
      const status = await saveSpotCall(spotCall)
      setSpotFeed(status)
      setSpotCall(status.call)
      setSpotCallError("")
    } catch (err) {
      setSpotCallError(err instanceof Error ? err.message : String(err))
    }
  }
  const focusCopy = focusRow?.text ?? ""
  const focusCalls = focus ? [focus.call, ...(analysis?.channels.find((channel) => channel.id === focus.id)?.callsigns ?? [])].filter(Boolean) : []
  const labels = (() => {
    if (!analysis) return []
    const spec = analysis.spectrogram
    const rows: number[] = []
    const out: { mark: StationMark; left: number; row: number }[] = []
    for (const mark of marks) {
      const left = fractionInView(mark.offsetHz, spec.freqMinHz, spec.binHz, spec.bins, shownView)
      if (left === null) continue
      // Stack labels that would overlap into up to three rows.
      let row = rows.findIndex((last) => left - last > 0.07)
      if (row < 0) row = Math.min(rows.length, 2)
      rows[row] = left
      out.push({ mark, left, row })
    }
    return out
  })()
  const stepRef = useRef<(direction: 1 | -1) => void>(() => {})
  stepRef.current = (direction) => {
    const from = focus?.rfHz ?? selectedRf ?? tunedRf ?? (direction > 0 ? -Infinity : Infinity)
    const next = nextStation(marks, from, direction)
    if (next) void pickStation(next)
  }

  async function pickStation(mark: StationMark) {
    setSelectedRf(mark.rfHz)
    // Without a radio there is nothing to move: following it here is enough.
    if (!catConnected && !listener) return
    try {
      const rf = mark.rfHz
      setStatus(await tuneRadio(rf, rf / 1000, { pitchHz, sideband, dialReference, iq }))
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not tune.")
    }
  }
  const listedSpots = sortSpots(filterSpots(spotRows, spotQuery), spotQuery)

  function shownKhz(offsetHz: number) {
    try {
      return spotKhz(shownDial * 1000, offsetHz, tune).toFixed(1)
    } catch {
      return "…"
    }
  }

  function spotRowKhz(spot: Spot) {
    if (typeof spot.rfHz === "number" && Number.isFinite(spot.rfHz)) return ((spot.rfHz + ritHz) / 1000).toFixed(1)
    return spot.frequencyKhz.toFixed(1)
  }
  function tuneFromClick(canvas: HTMLCanvasElement, clientX: number, shiftKey: boolean) {
    if (!analysis) return
    const spec = analysis.spectrogram
    const rect = canvas.getBoundingClientRect()
    const fraction = (clientX - rect.left) / (rect.width || 1)
    const hz = offsetHzInView(fraction, spec.freqMinHz, spec.binHz, spec.bins, shownView)
    if (shiftKey) {
      setWaterfall((view) => ({ ...view, centerHz: hz, zoom: Math.max(view.zoom, 2) }))
      return
    }
    try {
      const rf = rfHz(shownDial * 1000, hz, tune)
      const hit = stationAt(marks, rf, 40)
      setSelectedRf(hit ? hit.rfHz : rf)
      // A click on a station's trace tunes the station, not the pixel.
      if (hit) {
        void pickStation(hit)
        return
      }
    } catch {
      // The decoder is still loading: tune the pixel below.
    }
    void clickOffset(hz)
  }

  async function clickOffset(offsetHz: number) {
    if (!analysis) return
    try {
      const rf = rfHz(shownDial * 1000, offsetHz, tune)
      const khz = spotKhz(shownDial * 1000, offsetHz, tune)
      // The displayed pitch uses the radio's resolved sideband. The listener
      // still stores "auto" when that is what the dropdown says.
      setStatus(await tuneRadio(rf, khz, { pitchHz, sideband, dialReference, iq }))
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not tune.")
    }
  }

  async function clickSpot(spot: Spot) {
    // A spot keeps the RF it was heard on. Its audio offset only meant that
    // frequency under the dial it was copied on, which may have moved since.
    if (typeof spot.rfHz !== "number" || !Number.isFinite(spot.rfHz)) {
      await clickOffset(spot.frequencyHz)
      return
    }
    try {
      const rf = spot.rfHz + ritHz
      setStatus(await tuneRadio(rf, rf / 1000, { pitchHz, sideband, dialReference, iq }))
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not tune.")
    }
  }

  function pickSort(sort: SpotSort) {
    setSpotQuery((query) => ({
      ...query,
      sort,
      descending: query.sort === sort ? !query.descending : false,
    }))
  }

  return (
    <div className="flex h-full min-h-screen flex-col bg-abyss text-ink">
      <header className="flex flex-wrap items-center gap-3 border-b border-line px-4 py-3">
        <div className="mr-2">
          <div className="text-lg font-semibold tracking-[0.18em]">FATHOM</div>
          <div className="text-xs text-muted">every carrier, its own speed</div>
        </div>
        <div
          className="flex items-center gap-2 rounded-md border border-line px-2 py-1 text-xs"
          title={rig?.error || rig?.link || "Radio control"}
        >
          <span
            className={`h-2 w-2 rounded-full ${rig?.state === "connected" ? "bg-foam" : rig?.state === "reconnecting" ? "bg-amber" : "bg-muted"}`}
          />
          <span className="text-muted">{rigLabel(rig)}</span>
          {rig?.state === "connected" ? (
            <span className="font-mono text-ink">
              {((rig.frequencyHz ?? 0) / 1000).toFixed(3)} kHz {rig.mode} {rig.band ? `${rig.band} m` : ""}
            </span>
          ) : null}
        </div>
        <Button variant="outline" onClick={() => setRadioOpen((open) => !open)}>
          Radio
        </Button>
        <Button variant={settingsOpen ? "default" : "outline"} onClick={() => setSettingsOpen((open) => !open)}>
          Settings
        </Button>
        <div className="flex rounded-md border border-line p-0.5">
          <ModeButton active={mode === "offline"} onClick={() => setMode("offline")}>
            Offline
          </ModeButton>
          <ModeButton active={mode === "live"} onClick={() => { followServer.current = true; setMode("live") }}>
            Live
          </ModeButton>
        </div>
        <label className="flex items-center gap-2 text-xs text-muted">
          Dial kHz
          <input
            className="h-8 w-28 rounded-md border border-line bg-panel px-2 font-mono text-sm text-ink read-only:text-muted"
            inputMode="decimal"
            readOnly={rig?.state === "connected"}
            title={rig?.state === "connected" ? "The dial follows the radio" : "Dial frequency in kHz"}
            value={dialKhz}
            onChange={(event) => setDialKhz(Number(event.target.value) || 0)}
          />
        </label>
        <label className="flex items-center gap-2 text-xs text-muted" title="Arrow keys nudge 10 Hz. Shift is 50 Hz. With the radio connected this is RIT and does not move the VFO.">
          RIT Hz
          <input
            className="h-8 w-20 rounded-md border border-line bg-panel px-2 font-mono text-sm text-ink"
            inputMode="numeric"
            value={ritHz}
            onChange={(event) => setRitHz(Number(event.target.value) || 0)}
          />
        </label>
        <div className="ml-auto max-w-xl text-right text-xs text-muted">{status}</div>
        {busy ? (
          <div className="h-1 basis-full overflow-hidden rounded-full bg-line">
            <div className="h-full bg-amber transition-[width] duration-300" style={{ width: `${Math.round(progress * 100)}%` }} />
          </div>
        ) : null}
      </header>
      {radioOpen ? (
        <RadioSetup current={rig?.link} onChanged={() => void readRig().then((next) => next && setRig(next))} />
      ) : null}
      {settingsOpen ? (
        <section
          aria-label="Settings"
          className="flex flex-wrap items-center gap-3 border-b border-line bg-panel/60 px-4 py-3 text-xs text-muted"
        >
          <label className="flex items-center gap-2 text-xs text-muted">
            Pitch
            <input
              className="h-8 w-20 rounded-md border border-line bg-panel px-2 font-mono text-sm text-ink"
              inputMode="numeric"
              value={pitchHz}
              onChange={(event) => setPitchHz(Number(event.target.value) || 0)}
            />
          </label>
          <label className="flex items-center gap-2 text-xs text-muted">
            Sideband
            <select
              className="h-8 rounded-md border border-line bg-panel px-2 text-sm text-ink"
              title="Auto follows the radio on the listener. In the browser it is CW."
              value={sideband}
              onChange={(event) => setSideband(event.target.value)}
            >
              <option value="auto">Auto</option>
              <option value="cw">CW</option>
              <option value="cw-r">CW-R</option>
              <option value="usb">USB</option>
              <option value="lsb">LSB</option>
            </select>
          </label>
          <label className="flex items-center gap-2 text-xs text-muted">
            Dial reads
            <select
              className="h-8 rounded-md border border-line bg-panel px-2 text-sm text-ink"
              title="Auto uses a carrier dial for CW and CW-R, and a suppressed-carrier dial for USB and LSB."
              value={dialReference}
              onChange={(event) => setDialReference(event.target.value)}
            >
              <option value="auto">Auto</option>
              <option value="carrier">Carrier</option>
              <option value="suppressed">Suppressed carrier</option>
            </select>
          </label>
          <label className="flex items-center gap-2 text-xs text-muted">
            Copies
            <input
              className="h-8 w-14 rounded-md border border-line bg-panel px-2 font-mono text-sm text-ink"
              inputMode="numeric"
              title="Independent copies before a call is confirmed. Calls in Master.scp need one."
              value={copies}
              onChange={(event) => setCopies(Math.max(1, Number(event.target.value) || 1))}
            />
          </label>
          <label
            className="flex items-center gap-2 text-xs text-muted"
            title="Only decode carriers between these audio frequencies. Narrower is faster. 0–0 decodes everything."
          >
            Decode Hz
            <input
              className="h-8 w-16 rounded-md border border-line bg-panel px-2 font-mono text-sm text-ink"
              inputMode="numeric"
              aria-label="Decode band lower limit (Hz)"
              value={bandLowHz}
              onChange={(event) => setBandLowHz(Math.max(0, Number(event.target.value) || 0))}
            />
            –
            <input
              className="h-8 w-16 rounded-md border border-line bg-panel px-2 font-mono text-sm text-ink"
              inputMode="numeric"
              aria-label="Decode band upper limit (Hz)"
              value={bandHighHz}
              onChange={(event) => setBandHighHz(Math.max(0, Number(event.target.value) || 0))}
            />
          </label>
          <Button variant="outline" onClick={() => masterRef.current?.click()}>
            {masterName || "Master.scp"}
          </Button>
          {shell ? (
            <div className="flex basis-full flex-wrap items-center gap-2" role="group" aria-label="Logger spot feed">
              <span className="tracking-[0.12em]">LOGGER FEED</span>
              <label className="flex items-center gap-2">
                Your call
                <input
                  className="h-8 w-24 rounded-md border border-line bg-panel px-2 font-mono text-sm uppercase text-ink"
                  aria-label="Spotter callsign"
                  placeholder="N0CALL"
                  value={spotCall}
                  onChange={(event) => setSpotCall(event.target.value.toUpperCase())}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void applySpotCall()
                  }}
                />
              </label>
              <Button variant="outline" onClick={() => void applySpotCall()} disabled={spotCall === (spotFeed?.call ?? "")}>
                Save
              </Button>
              <span className={spotFeed?.error || spotCallError ? "text-red-300" : ""} data-testid="spot-feed">
                {spotCallError || (spotFeed ? describeFeed(spotFeed) : "Spot port starting…")}
              </span>
              <span title="In N1MM+ add it under Telnet clusters; in DXLab or Logger32 add a telnet cluster node.">
                Point N1MM+, DXLab or Logger32 at this address as a telnet cluster.
              </span>
            </div>
          ) : null}
          <input
            ref={masterRef}
            className="hidden"
            type="file"
            accept=".scp,.txt,text/plain"
            onChange={(event) => {
              const file = event.target.files?.[0]
              if (file) void takeMaster(file)
            }}
          />
          <label className="flex items-center gap-2">
            Floor
            <input
              type="range"
              min="0"
              max="0.8"
              step="0.05"
              value={waterfall.floor}
              onChange={(event) => setWaterfall((view) => ({ ...view, floor: Number(event.target.value) }))}
            />
          </label>
          <label className="flex items-center gap-2">
            Contrast
            <input
              type="range"
              min="0.1"
              max="1"
              step="0.05"
              value={waterfall.range}
              onChange={(event) => setWaterfall((view) => ({ ...view, range: Number(event.target.value) }))}
            />
          </label>
          <label className="flex items-center gap-2">
            Palette
            <select
              className="h-8 rounded-md border border-line bg-abyss px-2 text-ink"
              value={waterfall.palette}
              onChange={(event) =>
                setWaterfall((view) => ({ ...view, palette: event.target.value as WaterfallView["palette"] }))
              }
            >
              <option value="ocean">Ocean</option>
              <option value="heat">Heat</option>
              <option value="gray">Gray</option>
            </select>
          </label>
          <label className="flex items-center gap-2">
            Speed
            <select
              className="h-8 rounded-md border border-line bg-abyss px-2 text-ink"
              value={waterfall.speed}
              onChange={(event) => setWaterfall((view) => ({ ...view, speed: Number(event.target.value) }))}
            >
              <option value="1">1</option>
              <option value="2">2</option>
              <option value="4">4</option>
            </select>
          </label>
          <label className="flex items-center gap-2">
            History
            <input
              className="h-8 w-16 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
              inputMode="numeric"
              title="Waterfall columns kept"
              value={waterfall.history}
              onChange={(event) =>
                setWaterfall((view) => ({ ...view, history: Math.max(60, Number(event.target.value) || 60) }))
              }
            />
          </label>
        </section>
      ) : null}

      {mode === "offline" ? (
        <section
          className="flex flex-wrap items-center gap-3 border-b border-line bg-panel/60 px-4 py-3"
          onDragOver={(event) => event.preventDefault()}
          onDrop={(event) => {
            event.preventDefault()
            const file = event.dataTransfer.files[0]
            if (file) void takeFile(file)
          }}
        >
          <Button disabled={busy} onClick={() => fileRef.current?.click()}>
            <Upload size={16} />
            Open a recording
          </Button>
          <label className="flex items-center gap-2 text-xs text-muted">
            Raw / IQ rate
            <input
              className="h-8 w-24 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
              inputMode="numeric"
              value={rawRate}
              onChange={(event) => setRawRate(Number(event.target.value) || 0)}
            />
          </label>
          <p className="text-xs text-muted">
            WAV, MP3, FLAC, Ogg, AAC, and raw s16, f32, cf32, cs16, cu8. {fileName}
          </p>
          <input
            ref={fileRef}
            className="hidden"
            type="file"
            accept="audio/*,.wav,.mp3,.flac,.ogg,.opus,.m4a,.aac,.pcm,.s16,.f32,.cf32,.cs16,.cu8,.iq"
            onChange={(event) => {
              const file = event.target.files?.[0]
              if (file) void takeFile(file)
            }}
          />
        </section>
      ) : (
        <section className="flex flex-wrap items-center gap-3 border-b border-line bg-panel/60 px-4 py-3 text-sm">
          {listener ? null : (
            <Button variant={live || inputLost ? "default" : "outline"} onClick={() => void toggleMic()}>
              <Radio size={16} />
              {live || inputLost ? "Stop microphone" : "Microphone"}
            </Button>
          )}
          <label className="flex items-center gap-2 text-xs text-muted">
            Input
            <select
              className="h-8 max-w-xs rounded-md border border-line bg-abyss px-2 text-sm text-ink"
              value={listener ? serverDevice : browserDevice}
              onChange={(event) => {
                const value = event.target.value
                if (listener) void pickServerInput(value)
                else void pickBrowserInput(value)
              }}
            >
              <option value="">{listener ? "Default input" : "Default microphone"}</option>
              {listener
                ? (serverDevice && !serverInputs.includes(serverDevice) ? [serverDevice, ...serverInputs] : serverInputs).map((name) => (
                    <option key={name} value={name}>
                      {name}
                    </option>
                  ))
                : [
                    ...(browserDevice && !browserInputs.some((device) => device.id === browserDevice)
                      ? [{ id: browserDevice, label: inputLost || "Saved input" }]
                      : []),
                    ...browserInputs,
                  ].map((device) => (
                    <option key={device.id} value={device.id}>
                      {device.label}
                    </option>
                  ))}
            </select>
          </label>
          {listener ? null : (
            <>
              <label
                className="flex items-center gap-2 text-xs text-muted"
                title="I/Q is the stereo output of an SDR or a radio's I/Q port: left I, right Q. The dial is the centre of the band you see."
              >
                Format
                <select
                  className="h-8 rounded-md border border-line bg-abyss px-2 text-sm text-ink"
                  aria-label="Input format"
                  value={inputFormat.iq ? "iq" : "audio"}
                  onChange={(event) => void changeInputFormat({ ...inputFormat, iq: event.target.value === "iq" })}
                >
                  <option value="audio">Receiver audio</option>
                  <option value="iq">I/Q (stereo)</option>
                </select>
              </label>
              {inputFormat.iq ? (
                <label className="flex items-center gap-2 text-xs text-muted" title="Tick this if the band looks mirrored: stations below the centre show above it.">
                  <input
                    type="checkbox"
                    checked={inputFormat.swap}
                    onChange={(event) => void changeInputFormat({ ...inputFormat, swap: event.target.checked })}
                  />
                  Swap I/Q
                </label>
              ) : null}
              <Button
                variant={recording ? "default" : "outline"}
                disabled={!live}
                aria-pressed={recording}
                title={live ? "Record the input to a WAV you can open in Offline" : "Start the input to record"}
                onClick={() => (recording ? finishRecording() : startRecording())}
              >
                {recording ? `Stop and save ${formatClock(recordSeconds ?? 0)}` : "Record"}
              </Button>
            </>
          )}
          <p className="text-xs text-muted">
            {listener
              ? "Pick the sound card the listener decodes. DAX, AetherSDR, and a USB codec are listed here."
              : "Shift-click the waterfall to center the zoom without retuning. Shift with ←/→ nudges 50 Hz."}
          </p>
        </section>
      )}

      {listener ? (
        <section className="flex flex-wrap items-center gap-3 border-b border-line px-4 py-2 text-xs text-muted">
          <label className="flex items-center gap-2">
            Sensitivity {sensitivity.toFixed(1)}
            <input
              type="range"
              min="0.4"
              max="3"
              step="0.1"
              value={sensitivity}
              onChange={(event) => {
                const value = Number(event.target.value)
                setSensitivity(value)
                void postListener({ sensitivity: value })
              }}
            />
          </label>
          <label className="flex items-center gap-2">
            RTL gain dB
            <input
              className="h-8 w-16 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
              placeholder="auto"
              onBlur={(event) => {
                const text = event.target.value.trim()
                if (!text) void postListener({ gainAuto: true })
                else void postListener({ gainDb: Number(text) })
              }}
            />
          </label>
          <label className="flex items-center gap-2">
            AGC
            <input type="checkbox" defaultChecked onChange={(event) => void postListener({ agc: event.target.checked })} />
          </label>
          <label className="flex items-center gap-2">
            Direct
            <select
              className="h-8 rounded-md border border-line bg-abyss px-2 text-ink"
              defaultValue="2"
              onChange={(event) => void postListener({ directSampling: Number(event.target.value) })}
            >
              <option value="0">Off</option>
              <option value="1">I</option>
              <option value="2">Q</option>
            </select>
          </label>
          <label className="flex items-center gap-2">
            ppm
            <input
              className="h-8 w-16 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
              defaultValue="0"
              onBlur={(event) => void postListener({ ppm: Number(event.target.value) || 0 })}
            />
          </label>
          <label className="flex items-center gap-2">
            Center Hz
            <input
              className="h-8 w-28 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
              defaultValue="14025000"
              onBlur={(event) => void postListener({ centerHz: Number(event.target.value) || 0 })}
            />
          </label>
        </section>
      ) : null}
      {inputLost ? (
        <div className="border-b border-amber/40 bg-amber/10 px-4 py-2 text-sm text-amber">
          Input lost ({inputLost}). Fathom will listen again when that device comes back.
        </div>
      ) : null}
      {error ? <div className="border-b border-red-900 bg-red-950/50 px-4 py-2 text-sm text-red-200">{error}</div> : null}


      <section className="flex flex-wrap items-center gap-3 border-b border-line px-4 py-2 text-xs text-muted">
        <label className="flex items-center gap-2">
          Zoom
          <select
            className="h-8 rounded-md border border-line bg-abyss px-2 text-ink"
            value={waterfall.zoom}
            onChange={(event) => setWaterfall((view) => ({ ...view, zoom: Number(event.target.value) }))}
          >
            <option value="1">1×</option>
            <option value="2">2×</option>
            <option value="4">4×</option>
            <option value="8">8×</option>
          </select>
        </label>
        <label className="flex items-center gap-2" title="Show only the part of the spectrum your receiver's filter fills">
          <input
            type="checkbox"
            checked={waterfall.fit}
            onChange={(event) => setWaterfall((view) => ({ ...view, fit: event.target.checked, centerHz: null }))}
          />
          Fit to passband
        </label>
        <Button
          variant={waterfall.paused ? "default" : "outline"}
          onClick={() => setWaterfall((view) => ({ ...view, paused: !view.paused }))}
        >
          {waterfall.paused ? "Waterfall paused" : "Pause waterfall"}
        </Button>
        <span className="ml-auto">
          ↑/↓ next station · ←/→ nudge {catConnected ? "RIT" : "dial"} · click a trace or call to pick it
        </span>
      </section>
      <main className="grid min-h-0 flex-1 grid-cols-1 lg:grid-cols-[minmax(0,1.5fr)_minmax(320px,0.8fr)]">
        <section className="flex min-h-[320px] flex-col border-b border-line lg:border-r lg:border-b-0">
          <canvas
            ref={spectrumRef}
            className="h-16 w-full cursor-crosshair bg-abyss"
            title="Click to tune. Shift-click centers the zoom without zero-beating."
            onClick={(event) => tuneFromClick(event.currentTarget, event.clientX, event.shiftKey)}
          />
          <div className="relative min-h-0 flex-1">
            <canvas
              ref={waterfallRef}
              className="absolute inset-0 h-full w-full cursor-crosshair bg-black"
              title="Click to tune. Shift-click centers the zoom without zero-beating."
              onClick={(event) => tuneFromClick(event.currentTarget, event.clientX, event.shiftKey)}
            />
            <div className="pointer-events-none absolute inset-x-0 top-0 h-16" aria-label="Stations on the band">
              {labels.map((label) => (
                <button
                  key={label.mark.id}
                  type="button"
                  data-station={label.mark.call || undefined}
                  className={`pointer-events-auto absolute -translate-x-1/2 whitespace-nowrap rounded border px-1.5 py-px font-mono text-[11px] leading-4 shadow ${
                    focus?.id === label.mark.id
                      ? "border-amber bg-amber text-abyss"
                      : label.mark.confirmed
                        ? "border-amber/70 bg-abyss/85 font-semibold text-amber"
                        : "border-line bg-abyss/75 text-ink/80"
                  }`}
                  style={{ left: `${label.left * 100}%`, top: `${4 + label.row * 20}px` }}
                  title={`${label.mark.call || "Unknown call"} · ${(label.mark.rfHz / 1000).toFixed(1)} kHz · ${label.mark.wpm.toFixed(0)} WPM · ${label.mark.snrDb.toFixed(0)} dB`}
                  onClick={() => void pickStation(label.mark)}
                >
                  {label.mark.call || "?"}
                  {label.mark.calling ? <span className="ml-1 text-[9px] opacity-80">CQ</span> : null}
                </button>
              ))}
            </div>
          </div>
          <div className="relative h-6 border-t border-line text-[10px] text-muted">
            {ticks.map((tick) => (
              <span key={tick.left} className="absolute top-1 -translate-x-1/2 font-mono" style={{ left: tick.left }}>
                {tick.label}
              </span>
            ))}
          </div>
          <section aria-label="Tuned station" className="relative min-h-24 border-t border-line bg-panel/70 px-4 py-3">
            {live && !inputFormat.iq ? (
              <div className="float-right ml-4 flex items-center gap-2 text-xs text-muted" role="group" aria-label="Listen">
                <Button
                  variant={listening ? "default" : "outline"}
                  aria-pressed={listening}
                  title="Hear the followed station through a narrow filter (L)"
                  onClick={() => setListening((on) => !on)}
                >
                  {listening ? "Listening" : "Listen"}
                </Button>
                <span className="font-mono" data-testid="listen-at">
                  {monitorHz} Hz
                </span>
                <select
                  className="h-8 rounded-md border border-line bg-panel px-2 text-sm text-ink"
                  aria-label="Listen filter width"
                  value={monitorPrefs.widthHz}
                  onChange={(event) => setMonitorPrefs((prefs) => ({ ...prefs, widthHz: Number(event.target.value) }))}
                >
                  {MONITOR_WIDTHS.map((width) => (
                    <option key={width} value={width}>
                      {width ? `${width} Hz` : "Wide"}
                    </option>
                  ))}
                </select>
                <input
                  type="range"
                  min="0"
                  max="1"
                  step="0.05"
                  aria-label="Listen volume"
                  value={monitorPrefs.volume}
                  onChange={(event) => setMonitorPrefs((prefs) => ({ ...prefs, volume: Number(event.target.value) }))}
                />
              </div>
            ) : null}
            {focus ? (
              <>
                <div className="flex flex-wrap items-baseline gap-x-4 gap-y-1">
                  <span className="font-mono text-xl font-semibold tracking-wide text-amber">{focus.call || "No call yet"}</span>
                  <span className="font-mono text-sm text-ink">{(focus.rfHz / 1000).toFixed(2)} kHz</span>
                  <span className="font-mono text-xs text-muted">
                    {focus.wpm.toFixed(0)} WPM · {focus.snrDb.toFixed(0)} dB{focus.calling ? " · calling CQ" : ""}
                    {focus.confirmed ? " · confirmed" : ""}
                  </span>
                </div>
                <p className="mt-2 max-h-20 overflow-auto font-mono text-base leading-relaxed text-foam" data-testid="tuned-copy">
                  {focusCopy
                    ? markCopy(focusCopy, focusCalls).map((segment, index) => (
                        <span
                          key={index}
                          className={
                            segment.kind === "call"
                              ? "font-semibold text-amber"
                              : segment.kind === "cue"
                                ? "text-sky-300"
                                : segment.kind === "report"
                                  ? "text-pink-300"
                                  : undefined
                          }
                        >
                          {segment.text}
                        </span>
                      ))
                    : "…"}
                </p>
              </>
            ) : (
              <p className="text-sm text-muted">
                {marks.length
                  ? "Click a trace or a call, or press ↑ / ↓, to follow one station here."
                  : "Stations show up here, and on the waterfall, as soon as they are copied."}
              </p>
            )}
          </section>
        </section>
        <aside className="flex min-h-0 flex-col">
          <div className="flex flex-wrap items-center gap-2 border-b border-line px-3 py-2 text-xs text-muted">
            <span className="tracking-[0.16em]">SPOTS</span>
            <input
              className="h-7 w-20 rounded-md border border-line bg-abyss px-2 font-mono text-ink"
              placeholder="call"
              value={spotQuery.call}
              onChange={(event) => setSpotQuery((query) => ({ ...query, call: event.target.value }))}
            />
            <select
              className="h-7 rounded-md border border-line bg-abyss px-2 text-ink"
              value={spotQuery.band}
              onChange={(event) => setSpotQuery((query) => ({ ...query, band: event.target.value }))}
            >
              <option value="">All bands</option>
              {["160", "80", "60", "40", "30", "20", "17", "15", "12", "10", "6"].map((band) => (
                <option key={band} value={band}>
                  {band} m
                </option>
              ))}
            </select>
            <select
              className="h-7 rounded-md border border-line bg-abyss px-2 text-ink"
              value={spotQuery.validity}
              onChange={(event) =>
                setSpotQuery((query) => ({ ...query, validity: event.target.value as SpotQuery["validity"] }))
              }
            >
              <option value="all">All</option>
              <option value="confirmed">Confirmed</option>
              <option value="unconfirmed">Unconfirmed</option>
            </select>
            <label className="flex items-center gap-1">
              TTL min
              <input
                className="h-7 w-14 rounded-md border border-line bg-abyss px-2 font-mono text-ink"
                inputMode="numeric"
                value={spotTtlMin}
                onChange={(event) => setSpotTtlMin(Math.max(1, Number(event.target.value) || 1))}
              />
            </label>
            <Button
              variant="outline"
              onClick={() => {
                hideSpots(spotRows, hiddenSpots.current)
                setSpotRows([])
              }}
            >
              Clear
            </Button>
            <Button variant="outline" onClick={() => downloadText("fathom-spots.csv", spotsToCsv(listedSpots), "text/csv")}>
              CSV
            </Button>
            <Button
              variant="outline"
              onClick={() => downloadText("fathom-spots.adi", spotsToAdif(listedSpots, utcDate()), "application/octet-stream")}
            >
              ADIF
            </Button>
          </div>
          <div className="max-h-64 overflow-auto lg:max-h-none lg:flex-1">
            <table className="w-full text-left text-sm">
              <thead className="text-[10px] tracking-wide text-muted">
                <tr>
                  <SpotHead label="UTC" sort="utc" query={spotQuery} onSort={pickSort} />
                  <SpotHead label="Call" sort="call" query={spotQuery} onSort={pickSort} />
                  <SpotHead label="kHz" sort="khz" query={spotQuery} onSort={pickSort} />
                  <SpotHead label="WPM" sort="wpm" query={spotQuery} onSort={pickSort} />
                  <SpotHead label="dB" sort="db" query={spotQuery} onSort={pickSort} />
                </tr>
              </thead>
              <tbody>
                {listedSpots.map((spot, index) => (
                  <tr
                    key={`${spot.timeUtc}-${spot.callsign}-${spot.frequencyHz}-${index}`}
                    className={`cursor-pointer border-t border-line/70 hover:bg-panel ${spot.confirmed ? "" : "opacity-60"}`}
                    title={
                      spot.confirmed
                        ? "Tune the radio to this spot"
                        : `Unconfirmed, ${spot.copies ?? 0} of ${spot.copiesNeeded ?? copies} copies`
                    }
                    onClick={() => void clickSpot(spot)}
                  >
                    <td className="px-3 py-2 font-mono text-xs text-muted">{spot.timeUtc}</td>
                    <td className={`px-3 py-2 font-mono ${spot.confirmed ? "text-amber" : "text-muted"}`}>
                      {spot.callsign}
                      {spot.confirmed ? null : (
                        <span className="ml-2 text-[10px] uppercase tracking-wide"> unconfirmed</span>
                      )}
                    </td>
                    <td className="px-3 py-2 font-mono">{spotRowKhz(spot)}</td>
                    <td className="px-3 py-2 font-mono">{spot.wpm.toFixed(0)}</td>
                    <td className="px-3 py-2 font-mono">{spot.snrDb.toFixed(0)}</td>
                  </tr>
                ))}
                {!listedSpots.length ? (
                  <tr>
                    <td className="px-3 py-6 text-sm text-muted" colSpan={5}>
                      No spots yet. A call stays dim until it has been copied enough times near the same frequency.
                    </td>
                  </tr>
                ) : null}
              </tbody>
            </table>
          </div>
          <div className="flex items-center gap-2 border-t border-line px-3 py-2 text-xs text-muted">
            <span className="tracking-[0.16em]">COPY</span>
            <Button variant={copyPaused ? "default" : "outline"} onClick={() => setCopyPaused((paused) => !paused)}>
              {copyPaused ? "Copy paused" : "Pause copy"}
            </Button>
            <Button variant="outline" onClick={() => setCopyRows((rows) => clearCopy(rows))}>
              Clear copy
            </Button>
          </div>
          <div className="max-h-80 space-y-3 overflow-auto px-4 py-3 lg:max-h-72">
            {copyRows.map((channel) => (
              <article
                key={channel.id}
                className={`cursor-pointer rounded-md border bg-panel p-3 ${focus?.id === channel.id ? "border-amber" : "border-line"}`}
                onClick={() => {
                  const mark = marks.find((candidate) => candidate.id === channel.id)
                  if (mark) setSelectedRf(mark.rfHz)
                }}
              >
                <div className="flex flex-wrap items-center gap-3 font-mono text-xs text-muted">
                  {marks.find((mark) => mark.id === channel.id)?.call ? (
                    <span className="font-semibold text-amber">{marks.find((mark) => mark.id === channel.id)?.call}</span>
                  ) : null}
                  <span>{shownKhz(channel.frequencyHz)} kHz</span>
                  <span>{channel.wpm.toFixed(0)} WPM</span>
                  <span>{channel.snrDb.toFixed(0)} dB</span>
                  <button
                    className="rounded border border-line px-2 py-0.5 text-[10px] tracking-wide"
                    type="button"
                    onClick={(event) => {
                      event.stopPropagation()
                      setCopyRows((rows) => toggleLock(rows, channel.id))
                    }}
                  >
                    {channel.locked ? "Locked" : "Follow"}
                  </button>
                </div>
                <p className="mt-2 font-mono text-sm leading-relaxed text-foam">{channel.text || "…"}</p>
              </article>
            ))}
          </div>
        </aside>
      </main>
    </div>
  )
}

const RIG_POLL_MS = 250
// A new key: the old default (300–1200 Hz) was saved for everyone on first
// load, and a skimmer should copy the whole passband unless told otherwise.
const BAND_KEY = "fathom.decodeBand.v2"
/** Default decode band: everything the receiver passes. */
const DEFAULT_BAND = { low: 0, high: 0 }

function readBand(): { low: number; high: number } {
  try {
    const parsed = JSON.parse(localStorage.getItem(BAND_KEY) ?? "null") as { low?: unknown; high?: unknown } | null
    const low = typeof parsed?.low === "number" && parsed.low >= 0 ? parsed.low : DEFAULT_BAND.low
    const high = typeof parsed?.high === "number" && parsed.high >= 0 ? parsed.high : DEFAULT_BAND.high
    return { low, high }
  } catch {
    return { ...DEFAULT_BAND }
  }
}

interface LiveCapture {
  stream: MediaStream
  context: AudioContext
  source: MediaStreamAudioSourceNode
  node: AudioWorkletNode
  monitor: AudioMonitor
  workers: readonly Worker[]
  tap: MessagePort
  iq: boolean
}

type LiveMessage = {
  type?: string
  source?: string
  dialKhz?: number
  tune?: { sideband?: string; dial?: string }
  analysis?: Analysis
  update?: {
    bins?: number
    binHz?: number
    freqMinHz?: number
    sampleRate?: number
    dialKhz?: number
    columns?: { db: number[] }[]
    channels?: Analysis["channels"]
    spots?: Analysis["spots"]
  }
}

function foldSpectrum(
  ring: ColumnRing,
  current: Analysis | null,
  flat: ArrayLike<number>,
  bins: number,
  binHz: number,
  freqMinHz: number,
  sampleRate: number,
  dial: number,
  hop: number,
  channels: Analysis["channels"],
  spots: Analysis["spots"],
  view: WaterfallView,
  fresh: { current: number | "all" },
  replace: boolean,
  rfSign: number,
  followsRadio: boolean,
): Analysis {
  // The radio moved. Slide the history so old traces stay under their stations
  // instead of showing every station twice.
  const moved =
    followsRadio && current && !replace && ring.bins === bins ? retuneShiftBins(current.dialKhz, dial, binHz, rfSign) : 0
  if (moved !== 0) {
    ring.shift(moved)
    fresh.current = "all"
  }
  if (view.paused && current && !replace) {
    if (moved !== 0) {
      const columns = ring.snapshot()
      return {
        ...current,
        channels,
        spots,
        dialKhz: dial,
        spectrogram: { ...current.spectrogram, columns, columnCount: Math.floor(columns.length / Math.max(1, bins)) },
      }
    }
    fresh.current = 0
    return { ...current, channels, spots, dialKhz: dial }
  }
  const stored = absorbColumns(ring, bins, view.history, flat, Math.max(1, Math.round(view.speed)), replace)
  fresh.current = replace || moved !== 0 ? "all" : stored
  const columns = ring.snapshot()
  return {
    sampleRate,
    dialKhz: dial,
    spectrogram: {
      sampleRate,
      hop,
      bins,
      binHz,
      freqMinHz,
      columns,
      columnCount: Math.floor(columns.length / Math.max(1, bins)),
    },
    channels,
    spots,
  }
}

function downloadText(name: string, text: string, type: string) {
  const url = URL.createObjectURL(new Blob([text], { type }))
  const link = document.createElement("a")
  link.href = url
  link.download = name
  link.click()
  URL.revokeObjectURL(url)
}

function utcDate() {
  return new Date().toISOString().slice(0, 10).replace(/-/g, "")
}

function SpotHead({
  label,
  sort,
  query,
  onSort,
}: {
  label: string
  sort: SpotSort
  query: SpotQuery
  onSort: (sort: SpotSort) => void
}) {
  const mark = query.sort === sort ? (query.descending ? " ↓" : " ↑") : ""
  return (
    <th className="px-3 py-2 font-medium">
      <button className="tracking-wide" type="button" onClick={() => onSort(sort)}>
        {label}
        {mark}
      </button>
    </th>
  )
}

function postListener(body: object) {
  const headers: Record<string, string> = { "content-type": "application/json" }
  const token = apiToken()
  if (token) headers["x-api-token"] = token
  void fetch("/api/listener", { method: "POST", headers, body: JSON.stringify(body) }).catch(() => {})
}

function copyStatus(name: string, update: DecodeUpdate) {
  const carriers = `${update.carriers} carrier${update.carriers === 1 ? "" : "s"}`
  if (update.totalSeconds <= 0) return `Decoding ${name} in the background · ${carriers}`
  return `Copying ${name} · ${clock(update.doneSeconds)} of ${clock(update.totalSeconds)} · ${carriers}`
}

function clock(seconds: number) {
  const whole = Math.max(0, Math.round(seconds))
  const minutes = Math.floor(whole / 60)
  const remain = whole % 60
  return `${minutes}:${remain.toString().padStart(2, "0")}`
}

function ModeButton({ active, children, onClick }: { active: boolean; children: string; onClick: () => void }) {
  return (
    <button
      className={`rounded px-3 py-1 text-sm ${active ? "bg-amber text-abyss" : "text-muted"}`}
      onClick={onClick}
      type="button"
    >
      {children}
    </button>
  )
}
