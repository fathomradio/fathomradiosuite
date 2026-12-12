import { useState } from "react"
import { checkNumber } from "../field-limits"
import { inputClass } from "./Drawer"

/**
 * A number box that is checked when it loses focus (or on Enter): half-typed
 * text is left alone, junk keeps the old value, and out-of-range numbers are
 * clamped. Either case shows a note under the box.
 */
export function NumberInput({
  value,
  onCommit,
  min,
  max,
  integer = true,
  label,
  className = "w-20",
  disabled = false,
  placeholder,
}: {
  value: number
  onCommit: (value: number) => void
  min: number
  max: number
  integer?: boolean
  label: string
  className?: string
  disabled?: boolean
  placeholder?: string
}) {
  const [draft, setDraft] = useState<string | null>(null)
  const [note, setNote] = useState("")
  const commit = () => {
    if (draft === null) return
    const checked = checkNumber(draft, value, min, max, integer)
    setNote(checked.note)
    setDraft(null)
    if (checked.value !== value) onCommit(checked.value)
  }
  return (
    <>
      <input
        className={`${inputClass} ${className} font-mono`}
        inputMode={integer && min >= 0 ? "numeric" : "decimal"}
        aria-label={label}
        aria-invalid={note ? true : undefined}
        disabled={disabled}
        placeholder={placeholder}
        value={draft ?? String(value)}
        onChange={(event) => {
          setDraft(event.target.value)
          setNote("")
        }}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") event.currentTarget.blur()
          if (event.key === "Escape") {
            setDraft(null)
            setNote("")
          }
        }}
      />
      {note ? (
        <span className="basis-full text-[11px] text-amber" role="alert">
          {note}
        </span>
      ) : null}
    </>
  )
}
