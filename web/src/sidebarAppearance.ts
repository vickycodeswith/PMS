export type SidebarColorKey =
  | 'bg'
  | 'text'
  | 'activeBg'
  | 'activeText'
  | 'icon'
  | 'hoverBg'
  | 'hoverText'
  | 'border'

export type SidebarAppearance = Partial<Record<SidebarColorKey, string>>

export interface SidebarColorField {
  key: SidebarColorKey
  cssVar: string
  label: string
  swatches: string[]
  darkDefault: string
  lightDefault: string
}

export const SIDEBAR_COLOR_FIELDS: SidebarColorField[] = [
  {
    key: 'bg',
    cssVar: '--sb-bg',
    label: 'Sidebar background colour',
    swatches: ['#0d0d0f', '#0b2e33', '#0f172a', '#18181b', '#f4f4f5', '#ffffff'],
    darkDefault: '#0d0d0f',
    lightDefault: '#f8f9fa',
  },
  {
    key: 'text',
    cssVar: '--sb-text',
    label: 'Sidebar menu text colour',
    swatches: ['#a1a1aa', '#e4e4e7', '#cbd5e1', '#d1fae5', '#374151', '#111827'],
    darkDefault: '#a1a1aa',
    lightDefault: '#4b5563',
  },
  {
    key: 'activeBg',
    cssVar: '--sb-active-bg',
    label: 'Active menu item background',
    swatches: ['#0d2c22', '#134e4a', '#1e293b', '#27272a', '#d1fae5', '#e5e7eb'],
    darkDefault: '#0d2c22',
    lightDefault: '#e6f6f0',
  },
  {
    key: 'activeText',
    cssVar: '--sb-active-text',
    label: 'Active menu item text colour',
    swatches: ['#34d399', '#5eead4', '#93c5fd', '#f5f5f5', '#065f46', '#111827'],
    darkDefault: '#34d399',
    lightDefault: '#0b6e4f',
  },
  {
    key: 'icon',
    cssVar: '--sb-icon',
    label: 'Menu icon colour',
    swatches: ['#94949e', '#cbd5e1', '#34d399', '#5eead4', '#6b7280', '#374151'],
    darkDefault: '#a1a1aa',
    lightDefault: '#4b5563',
  },
  {
    key: 'hoverBg',
    cssVar: '--sb-hover-bg',
    label: 'Menu hover background colour',
    swatches: ['#1d2024', '#164e63', '#1e293b', '#27272a', '#e4e4e7', '#f3f4f6'],
    darkDefault: '#1d2024',
    lightDefault: '#eceff1',
  },
  {
    key: 'hoverText',
    cssVar: '--sb-hover-text',
    label: 'Menu hover text colour',
    swatches: ['#f5f5f5', '#ffffff', '#e2e8f0', '#6ee7b7', '#111827', '#0f172a'],
    darkDefault: '#f5f5f5',
    lightDefault: '#111827',
  },
  {
    key: 'border',
    cssVar: '--sb-border',
    label: 'Sidebar border colour',
    swatches: ['#292b2f', '#1e3a42', '#334155', '#3f3f46', '#d4d4d8', '#e5e7eb'],
    darkDefault: '#292b2f',
    lightDefault: '#e2e5e9',
  },
]

export interface SidebarPreset {
  id: string
  name: string
  colors: SidebarAppearance
}

export const SIDEBAR_PRESETS: SidebarPreset[] = [
  { id: 'default', name: 'Default (Theme)', colors: {} },
  {
    id: 'emerald',
    name: 'Midnight Emerald',
    colors: {
      bg: '#09110e',
      text: '#a7bcb4',
      activeBg: '#0d2c22',
      activeText: '#34d399',
      icon: '#8ea89f',
      hoverBg: '#12211c',
      hoverText: '#f0fdf7',
      border: '#1f362e',
    },
  },
  {
    id: 'slate',
    name: 'Slate Charcoal',
    colors: {
      bg: '#111317',
      text: '#b4bcc8',
      activeBg: '#22262e',
      activeText: '#f3f4f6',
      icon: '#9aa4b2',
      hoverBg: '#1a1d23',
      hoverText: '#ffffff',
      border: '#2c313c',
    },
  },
  {
    id: 'navy',
    name: 'Deep Navy',
    colors: {
      bg: '#0b1220',
      text: '#a8b7d0',
      activeBg: '#172542',
      activeText: '#93c5fd',
      icon: '#8ea4c8',
      hoverBg: '#131d33',
      hoverText: '#f8fafc',
      border: '#233252',
    },
  },
  {
    id: 'teal',
    name: 'Deep Teal',
    colors: {
      bg: '#0b2e33',
      text: '#b8d7d9',
      activeBg: '#134e52',
      activeText: '#c9f1e8',
      icon: '#99c5c9',
      hoverBg: '#103e44',
      hoverText: '#f8f9f6',
      border: '#1d4d54',
    },
  },
  {
    id: 'ivory',
    name: 'Light Ivory',
    colors: {
      bg: '#f8f9f6',
      text: '#374151',
      activeBg: '#d8f3e9',
      activeText: '#0b5241',
      icon: '#4b5563',
      hoverBg: '#eceee9',
      hoverText: '#111827',
      border: '#d5d9d2',
    },
  },
]

export function isValidHexColor(value: string): boolean {
  return /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.test(value.trim())
}

export function normalizeHex(value: string): string {
  const v = value.trim().toLowerCase()
  if (/^#[0-9a-f]{3}$/.test(v)) {
    return `#${v[1]}${v[1]}${v[2]}${v[2]}${v[3]}${v[3]}`
  }
  return v
}

export function parseSidebarAppearance(raw: unknown): SidebarAppearance {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {}
  const src = raw as Record<string, unknown>
  const out: SidebarAppearance = {}
  for (const field of SIDEBAR_COLOR_FIELDS) {
    const val = src[field.key]
    if (typeof val === 'string' && isValidHexColor(val)) {
      out[field.key] = normalizeHex(val)
    }
  }
  return out
}

export function applySidebarAppearance(raw: unknown) {
  const prefs = parseSidebarAppearance(raw)
  const style = document.documentElement.style
  for (const field of SIDEBAR_COLOR_FIELDS) {
    const val = prefs[field.key]
    if (val) style.setProperty(field.cssVar, val)
    else style.removeProperty(field.cssVar)
  }
}

export function sidebarAppearanceToVars(prefs: SidebarAppearance): React.CSSProperties {
  const vars: Record<string, string> = {}
  for (const field of SIDEBAR_COLOR_FIELDS) {
    const val = prefs[field.key]
    if (val && isValidHexColor(val)) vars[field.cssVar] = normalizeHex(val)
  }
  return vars as React.CSSProperties
}

function luminance(hex: string): number | null {
  if (!isValidHexColor(hex)) return null
  const n = normalizeHex(hex)
  const rgb = [n.slice(1, 3), n.slice(3, 5), n.slice(5, 7)].map((c) => {
    const s = parseInt(c, 16) / 255
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

export function contrastRatio(fg: string, bg: string): number | null {
  const l1 = luminance(fg)
  const l2 = luminance(bg)
  if (l1 === null || l2 === null) return null
  const lighter = Math.max(l1, l2)
  const darker = Math.min(l1, l2)
  return (lighter + 0.05) / (darker + 0.05)
}
