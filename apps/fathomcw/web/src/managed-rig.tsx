import { useEffect, useMemo, useState } from "react"
import { Button } from "./components/ui/button"
import { tauriInvoke } from "./rig-client"
import { isNetworkDevice, modelLabel, searchModels, wantsCivAddress, type RigModel } from "./rig-models"
import { useRigModels } from "./use-rig-models"

// The desktop app's managed rigctld: pick any radio the installed Hamlib
// supports, say how it is connected, and Fathom starts and watches rigctld.

export type RigctldConfig = {
  model: number
  device: string
  baud: number
  data_bits: number | null
  stop_bits: number | null
  handshake: string
  dtr: string
  rts: string
  civaddr: string
  extra: string
  listen: string
  share_on_network: boolean
  path: string
}

export type RigctldStatus = {
  state: string
  ours: boolean
  listen?: string | null
  program?: string | null
  version?: string | null
  pid?: number | null
  restarts: number
  error?: string | null
  log: string[]
  radioOk: boolean
  warning?: string | null
}

type Panel = { enabled: boolean; config: RigctldConfig; status: RigctldStatus; link: string }

const DEFAULT_CONFIG: RigctldConfig = {
  model: 0,
  device: "",
  baud: 0,
  data_bits: null,
  stop_bits: null,
  handshake: "",
  dtr: "",
  rts: "",
  civaddr: "",
  extra: "",
  listen: "127.0.0.1:4532",
  share_on_network: false,
  path: "",
}

const BAUDS = [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200]

const selectClass = "h-8 rounded-md border border-line bg-abyss px-2 text-sm text-ink"
const inputClass = "h-8 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
const labelClass = "flex items-center gap-2 text-xs text-muted"

/** Searchable list of every model the installed Hamlib reports. */
export function ModelPicker({
  models,
  value,
  onChange,
  source,
}: {
  models: RigModel[]
  value: number
  onChange: (id: number) => void
  source?: string
}) {
  const [query, setQuery] = useState("")
  const shown = useMemo(() => searchModels(models, query), [models, query])
  const current = models.find((row) => row.id === value)
  return (
    <div className="flex flex-col gap-1">
      <div className="flex flex-wrap items-center gap-2">
        <label className={labelClass}>
          Radio
          <input
            className={`${inputClass} w-56`}
            placeholder="Search maker, model or number"
            aria-label="Search radio models"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        </label>
        <select
          className={`${selectClass} max-w-[22rem]`}
          aria-label="Radio model"
          value={current ? String(current.id) : ""}
          onChange={(event) => onChange(Number(event.target.value))}
        >
          <option value="">{models.length ? `Choose one of ${models.length} models` : "Loading models…"}</option>
          {current && !shown.includes(current) ? <option value={current.id}>{optionText(current)}</option> : null}
          {shown.map((row) => (
            <option key={row.id} value={row.id}>
              {optionText(row)}
            </option>
          ))}
        </select>
        {current ? <StatusBadge status={current.status} /> : null}
      </div>
      {source ? <p className="text-[11px] text-muted">Models from {source}.</p> : null}
    </div>
  )
}

/** A saved DTR/RTS value as the select shows it: empty and OFF are both off. */
function lineChoice(value: string) {
  const upper = value.trim().toUpperCase()
  if (upper === "ON" || upper === "HIGH" || upper === "1") return "ON"
  if (upper === "UNSET") return "Unset"
  return ""
}

function optionText(row: RigModel) {
  return `${modelLabel(row)} · ${row.id} · ${row.status}`
}

function StatusBadge({ status }: { status: string }) {
  const stable = status.toLowerCase() === "stable"
  return (
    <span
      title="Hamlib's own rating of this radio's driver"
      className={`rounded border px-1.5 py-0.5 text-[11px] ${stable ? "border-line text-muted" : "border-amber text-amber"}`}
    >
      {status || "unknown"}
    </span>
  )
}

export function ManagedRigctld({ ports, onChanged }: { ports: string[]; onChanged: () => void }) {
  const [config, setConfig] = useState<RigctldConfig>(DEFAULT_CONFIG)
  const [panel, setPanel] = useState<Panel | null>(null)
  const [transport, setTransport] = useState<"serial" | "network">("serial")
  const [busy, setBusy] = useState(false)
  const [note, setNote] = useState("")
  const [found, setFound] = useState("")
  const [modelsFrom, setModelsFrom] = useState("")
  const { models, source } = useRigModels(modelsFrom)
  const current = models.find((row) => row.id === config.model)

  useEffect(() => {
    const invoke = tauriInvoke()
    if (!invoke) return
    void (invoke("rigctld_status") as Promise<Panel>).then((body) => {
      setPanel(body)
      if (body.config.model) {
        setConfig({ ...DEFAULT_CONFIG, ...body.config })
        setTransport(isNetworkDevice(body.config.device) ? "network" : "serial")
      }
    })
  }, [])

  // Keep the status and stderr lines fresh while the panel is open.
  useEffect(() => {
    const invoke = tauriInvoke()
    if (!invoke) return
    const id = window.setInterval(() => {
      void (invoke("rigctld_status") as Promise<Panel>).then((body) => setPanel(body)).catch(() => {})
    }, 2000)
    return () => window.clearInterval(id)
  }, [])

  function set<K extends keyof RigctldConfig>(key: K, value: RigctldConfig[K]) {
    setConfig((now) => ({ ...now, [key]: value }))
  }

  // The program is picked in the shell's own file dialog; the page never names a path.
  async function program(command: "find" | "choose" | "auto") {
    const invoke = tauriInvoke()
    if (!invoke) return
    try {
      const body = (
        command === "find" ? await invoke("rigctld_find") : await invoke("rigctld_choose_program", { clear: command === "auto" })
      ) as { path: string; version?: string }
      setFound(`${body.path}${body.version ? ` · ${body.version}` : ""}`)
      if (command !== "find") {
        set("path", command === "auto" ? "" : body.path)
        setModelsFrom(body.path)
      }
    } catch (err) {
      setFound(String(err))
    }
  }

  async function start() {
    const invoke = tauriInvoke()
    if (!invoke) return
    setBusy(true)
    setNote("")
    try {
      // An untouched port list means the first port listed.
      const device = transport === "serial" && !config.device ? ports[0] ?? "" : config.device
      const body = (await invoke("rigctld_apply", { config: { ...config, device } })) as Panel
      setPanel(body)
      onChanged()
    } catch (err) {
      setNote(String(err))
    } finally {
      setBusy(false)
    }
  }

  async function stop() {
    const invoke = tauriInvoke()
    if (!invoke) return
    setBusy(true)
    try {
      setPanel((await invoke("rigctld_stop")) as Panel)
      onChanged()
    } catch (err) {
      setNote(String(err))
    } finally {
      setBusy(false)
    }
  }

  const status = panel?.status
  const serial = transport === "serial"
  return (
    <div className="flex flex-col gap-3">
      <ModelPicker models={models} value={config.model} onChange={(id) => set("model", id)} source={source} />
      <div className="flex flex-wrap items-center gap-2">
        <label className={labelClass}>
          Connection
          <select
            className={selectClass}
            aria-label="Connection"
            value={transport}
            onChange={(event) => {
              const next = event.target.value === "network" ? "network" : "serial"
              setTransport(next)
              set("device", next === "serial" ? ports[0] ?? "" : "")
            }}
          >
            <option value="serial">Serial or USB</option>
            <option value="network">Network (LAN)</option>
          </select>
        </label>
        {serial ? (
          <>
            <label className={labelClass}>
              Port
              <select className={`${selectClass} font-mono`} aria-label="Serial port" value={config.device || ports[0] || ""} onChange={(event) => set("device", event.target.value)}>
                <option value="">Select a port</option>
                {ports.map((port) => (
                  <option key={port} value={port}>
                    {port}
                  </option>
                ))}
                {config.device && !ports.includes(config.device) ? <option value={config.device}>{config.device}</option> : null}
              </select>
            </label>
            <label className={labelClass}>
              Baud
              <select className={`${selectClass} font-mono`} aria-label="Baud" value={String(config.baud)} onChange={(event) => set("baud", Number(event.target.value))}>
                <option value="0">Model default</option>
                {BAUDS.map((baud) => (
                  <option key={baud} value={baud}>
                    {baud}
                  </option>
                ))}
              </select>
            </label>
          </>
        ) : (
          <label className={labelClass}>
            Radio address
            <input
              className={`${inputClass} w-48`}
              aria-label="Radio address"
              placeholder="192.168.1.20:50001"
              value={config.device}
              onChange={(event) => set("device", event.target.value)}
            />
          </label>
        )}
        {wantsCivAddress(current) || config.civaddr ? (
          <label className={labelClass}>
            CI-V address
            <input
              className={`${inputClass} w-20`}
              aria-label="CI-V address"
              placeholder="default"
              value={config.civaddr}
              onChange={(event) => set("civaddr", event.target.value)}
            />
          </label>
        ) : null}
      </div>
      {serial ? (
        <p className="text-[11px] text-muted">
          A radio with a USB cable shows up as a serial port: COM3 on Windows, /dev/ttyUSB0 or /dev/ttyACM0 on Linux, /dev/cu.usbserial… on a Mac.
        </p>
      ) : null}
      <details className="rounded-md border border-line px-3 py-2">
        <summary className="cursor-pointer text-xs text-muted">Serial line, extra options and rigctld program</summary>
        <div className="mt-2 flex flex-col gap-2">
          {serial ? (
            <div className="flex flex-wrap items-center gap-2">
              <label className={labelClass}>
                Data bits
                <select className={selectClass} aria-label="Data bits" value={config.data_bits ?? ""} onChange={(event) => set("data_bits", event.target.value ? Number(event.target.value) : null)}>
                  <option value="">Default</option>
                  <option value="7">7</option>
                  <option value="8">8</option>
                </select>
              </label>
              <label className={labelClass}>
                Stop bits
                <select className={selectClass} aria-label="Stop bits" value={config.stop_bits ?? ""} onChange={(event) => set("stop_bits", event.target.value ? Number(event.target.value) : null)}>
                  <option value="">Default</option>
                  <option value="1">1</option>
                  <option value="2">2</option>
                </select>
              </label>
              <label className={labelClass}>
                Handshake
                <select className={selectClass} aria-label="Handshake" value={config.handshake} onChange={(event) => set("handshake", event.target.value)}>
                  <option value="">Default</option>
                  <option value="None">None</option>
                  <option value="XONXOFF">XON/XOFF</option>
                  <option value="Hardware">Hardware (RTS/CTS)</option>
                </select>
              </label>
              {(["dtr", "rts"] as const).map((line) => (
                <label key={line} className={labelClass}>
                  {line.toUpperCase()}
                  <select className={selectClass} aria-label={line.toUpperCase()} value={lineChoice(config[line])} onChange={(event) => set(line, event.target.value)}>
                    <option value="">Off (default)</option>
                    <option value="ON">On</option>
                    <option value="Unset">Driver default</option>
                  </select>
                </label>
              ))}
            </div>
          ) : null}
          <label className="flex flex-col gap-1 text-xs text-muted">
            Extra options (Hamlib settings as name=value, one per line or comma separated)
            <textarea
              className="min-h-14 rounded-md border border-line bg-abyss px-2 py-1 font-mono text-sm text-ink"
              aria-label="Extra options"
              placeholder="post_write_delay=10"
              value={config.extra}
              onChange={(event) => set("extra", event.target.value)}
            />
          </label>
          <div className="flex flex-wrap items-center gap-2">
            <label className={labelClass}>
              Listen on
              <input className={`${inputClass} w-40`} aria-label="Listen address" value={config.listen} onChange={(event) => set("listen", event.target.value)} />
            </label>
            <label className={labelClass}>
              <input
                type="checkbox"
                aria-label="Share the radio on the network"
                checked={config.share_on_network}
                onChange={(event) => set("share_on_network", event.target.checked)}
              />
              Share the radio on the network
            </label>
          </div>
          {config.share_on_network ? (
            <p className="text-[11px] text-amber">
              rigctld has no password: anyone who can reach this computer on the listen address can tune and key the radio. Leave this off unless the network is yours.
            </p>
          ) : null}
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-xs text-muted">rigctld program</span>
            <span className="font-mono text-xs text-ink">{config.path || "found automatically"}</span>
            <Button variant="outline" onClick={() => void program("choose")}>
              Choose…
            </Button>
            {config.path ? (
              <Button variant="outline" onClick={() => void program("auto")}>
                Find automatically
              </Button>
            ) : (
              <Button variant="outline" onClick={() => void program("find")}>
                Show which
              </Button>
            )}
          </div>
          {found ? <p className="font-mono text-[11px] text-muted">{found}</p> : null}
          <p className="text-[11px] text-muted">
            If something already answers on the listen address, Fathom uses it and starts nothing. Fathom only stops a rigctld it started.
          </p>
        </div>
      </details>
      <div className="flex flex-wrap items-center gap-2">
        <Button disabled={busy || !config.model} onClick={() => void start()}>
          {busy ? "Starting…" : "Start rigctld and connect"}
        </Button>
        <Button variant="outline" disabled={busy || !status || status.state === "off"} onClick={() => void stop()}>
          Stop
        </Button>
        <span className="font-mono text-xs text-muted">rigctld:{config.listen || "127.0.0.1:4532"}</span>
      </div>
      {note ? <p className="text-xs text-foam">{note}</p> : null}
      {status ? <RigctldStatusView status={status} /> : null}
    </div>
  )
}

const STATE_TEXT: Record<string, string> = {
  off: "Off",
  starting: "Starting",
  running: "Running",
  external: "Using a rigctld that was already running",
  restarting: "Restarting",
  failed: "Stopped with an error",
}

export function RigctldStatusView({ status }: { status: RigctldStatus }) {
  if (status.state === "off") return null
  const bits = [
    STATE_TEXT[status.state] ?? status.state,
    status.pid ? `pid ${status.pid}` : "",
    status.restarts ? `${status.restarts} restart${status.restarts === 1 ? "" : "s"}` : "",
    status.state === "running" ? (status.radioOk ? "radio answering" : "radio not answering") : "",
  ].filter(Boolean)
  return (
    <div className="flex flex-col gap-1 rounded-md border border-line px-3 py-2 text-xs" aria-label="rigctld status">
      <p className="text-ink">
        rigctld: {bits.join(" · ")}
        {status.version ? <span className="text-muted"> · {status.version}</span> : null}
      </p>
      {status.error ? <p className="text-amber">{status.error}</p> : null}
      {status.warning ? <p className="text-amber">{status.warning}</p> : null}
      {status.log.length ? (
        <details>
          <summary className="cursor-pointer text-muted">Last rigctld messages</summary>
          <pre className="mt-1 max-h-40 overflow-auto whitespace-pre-wrap font-mono text-[11px] text-muted">{status.log.slice(-12).join("\n")}</pre>
        </details>
      ) : null}
    </div>
  )
}
