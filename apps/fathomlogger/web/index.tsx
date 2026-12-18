import { applyTheme, THEMES, type ThemeName } from "@fathom/theme"
import { Button } from "@fathom/ui"

export function ThemePicker({ value, onChange }: {
  value: ThemeName
  onChange: (theme: ThemeName) => void
}) {
  return <div role="group" aria-label="Theme">
    {THEMES.map(name => <Button key={name} aria-pressed={value === name}
      variant={value === name ? "default" : "outline"}
      onClick={() => onChange(applyTheme(name))}>
      {name[0].toUpperCase() + name.slice(1)}
    </Button>)}
  </div>
}
