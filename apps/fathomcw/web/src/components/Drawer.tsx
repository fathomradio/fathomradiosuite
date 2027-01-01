import type { ReactNode } from "react"
import { SettingsGroup, SettingsRow, SidePanel } from "@fathom/ui"

export type DrawerTab = { id: string; label: string }

/** A window along the right edge, so the waterfall keeps its height. */
export function Drawer({ open, title, tabs, tab, onTab, onClose, children }: {
  open: boolean
  title: string
  /** Without tabs it is one page. */
  tabs?: readonly DrawerTab[]
  tab?: string
  onTab?: (id: string) => void
  onClose: () => void
  children: ReactNode
}) {
  return open ? <SidePanel title={title} tabs={tabs} tab={tab} onTab={onTab} onClose={onClose}>{children}</SidePanel> : null
}

export const Field = SettingsRow
export const Group = SettingsGroup

export const inputClass = "h-8 max-w-full rounded-md border border-line bg-panel px-2 text-sm text-ink disabled:opacity-50"
