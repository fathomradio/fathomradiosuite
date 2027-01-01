// SPDX-License-Identifier: GPL-2.0-or-later
import { THEME_GROUPS, themeLabel, type ThemeName } from "@fathom/theme/names"

import { SettingsGroup, SettingsRow } from "./side-panel"
import { readUnits, UNIT_NAMES, type Units } from "./units"
import { ZoomControl, type Zoom } from "./zoom-control"

const SELECT = "h-8 min-w-0 max-w-full rounded-md border border-line bg-abyss px-2 text-sm text-ink"

export function ThemeSelect({ theme, onTheme }: { theme: ThemeName; onTheme: (name: ThemeName) => void }) {
  return (
    <select aria-label="Theme" className={SELECT} value={theme} onChange={(e) => onTheme(e.target.value as ThemeName)}>
      {THEME_GROUPS.map((g) => (
        <optgroup key={g.label} label={g.label}>{g.themes.map((t) => <option key={t} value={t}>{themeLabel(t)}</option>)}</optgroup>
      ))}
    </select>
  )
}

/** Theme, units and window zoom, the same in the Display settings of every app. */
export function DisplaySettings({ theme, onTheme, themeNote, units, onUnits, zoom }: {
  theme: ThemeName
  onTheme: (name: ThemeName) => void
  themeNote?: string
  /** Leave out where the app shows no distances. */
  units?: Units
  onUnits?: (units: Units) => void
  zoom?: Zoom | null
}) {
  return (
    <SettingsGroup title="Appearance">
      <SettingsRow label="Theme" hint={themeNote}><ThemeSelect theme={theme} onTheme={onTheme} /></SettingsRow>
      {units && onUnits && (
        <SettingsRow label="Units">
          <select aria-label="Units" className={SELECT} value={units} onChange={(e) => onUnits(readUnits(e.target.value))}>
            {Object.entries(UNIT_NAMES).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
          </select>
        </SettingsRow>
      )}
      {zoom && <SettingsRow label="Zoom"><ZoomControl zoom={zoom} /></SettingsRow>}
    </SettingsGroup>
  )
}
