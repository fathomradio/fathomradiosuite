/** One radio, as the station's report names it. */
export type RadioReport = {
  name: string
  state: string
  freq_hz: number
  mode?: string
}

/** What `fathom_ipc::ChosenRadio::look` gives. */
export type RadioChoices = {
  /** Null is the usual station. */
  chosen: string | null
  radios: RadioReport[]
  problem: string | null
}

export type RadioOption = { value: string; text: string; off: boolean }

const RUNS = ["quiet", "receives", "transmits"]

/** What the list offers. Empty when there is nothing to choose. */
export function radioOptions(choices: RadioChoices | null): RadioOption[] {
  if (!choices || (choices.radios.length < 2 && !choices.chosen)) return []
  const options = choices.radios.map((r) => {
    const dial = r.freq_hz ? `${(r.freq_hz / 1e6).toFixed(3)} MHz${r.mode ? ` ${r.mode}` : ""}` : ""
    const runs = RUNS.includes(r.state)
    return { value: r.name, text: [r.name, runs ? dial : "not running"].filter(Boolean).join(", "), off: !runs }
  })
  const { chosen } = choices
  // One that is gone stays in the list, so that the choice is seen.
  if (chosen && !options.some((o) => o.value === chosen)) options.push({ value: chosen, text: `${chosen}, not running`, off: true })
  return [{ value: "", text: "The usual station", off: false }, ...options]
}
