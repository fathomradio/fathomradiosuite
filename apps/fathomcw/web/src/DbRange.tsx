import { Field } from "./components/Drawer"

/** Low and high dB of a scale, as two sliders. Relative to the noise when `auto`. */
export function DbRange({ label, auto, low, high, onChange }: { label: string; auto: boolean; low: number; high: number; onChange: (low: number, high: number) => void }) {
  const [min, max] = auto ? [-30, 110] : [-180, 10]
  const unit = auto ? "dB over noise" : "dBFS"
  return (
    <Field label={label} hint={`Bottom and top of the scale, ${unit}.`}>
      <div className="grid grid-cols-[3.5rem_1fr_3rem] items-center gap-x-2 gap-y-1 text-xs">
        <span className="text-muted">Bottom</span>
        <input
          type="range"
          min={min}
          max={max}
          step="1"
          aria-label={`${label} bottom`}
          value={low}
          onChange={(event) => {
            const next = Number(event.target.value)
            onChange(Math.min(next, high - 3), high)
          }}
        />
        <span className="font-mono">{low > 0 && auto ? `+${low}` : low}</span>
        <span className="text-muted">Top</span>
        <input
          type="range"
          min={min}
          max={max}
          step="1"
          aria-label={`${label} top`}
          value={high}
          onChange={(event) => {
            const next = Number(event.target.value)
            onChange(low, Math.max(next, low + 3))
          }}
        />
        <span className="font-mono">{high > 0 && auto ? `+${high}` : high}</span>
      </div>
    </Field>
  )
}
