import { useCallback, useEffect, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { api, type Me } from './api'
import { useMe, useToast } from './ui'

export type ThemeMode = 'light' | 'warm' | 'dark'
export type MenuTextMode = 'white' | 'black'
export type MenuHighlightMode = 'yellow' | 'green' | 'blue' | 'red'

export interface AppearancePrefs {
  theme: ThemeMode
  menuText: MenuTextMode
  menuHighlight: MenuHighlightMode
}

export const DEFAULT_APPEARANCE: AppearancePrefs = {
  theme: 'dark',
  menuText: 'white',
  menuHighlight: 'green',
}

export const THEME_OPTIONS: { id: ThemeMode; label: string; dot: string }[] = [
  { id: 'light', label: 'Light', dot: '#f8f9fa' },
  { id: 'warm', label: 'Warm', dot: '#efe4d0' },
  { id: 'dark', label: 'Dark', dot: '#111315' },
]

export const MENU_TEXT_OPTIONS: { id: MenuTextMode; label: string; dot: string }[] = [
  { id: 'white', label: 'White', dot: '#f5f5f5' },
  { id: 'black', label: 'Black', dot: '#18181b' },
]

export const MENU_HIGHLIGHT_OPTIONS: { id: MenuHighlightMode; label: string; dot: string }[] = [
  { id: 'yellow', label: 'Yellow', dot: '#eab308' },
  { id: 'green', label: 'Green', dot: '#16a879' },
  { id: 'blue', label: 'Blue', dot: '#3b82f6' },
  { id: 'red', label: 'Red', dot: '#ef4444' },
]

const STORAGE_KEY = 'pms-appearance'
const LEGACY_THEME_KEY = 'tc-theme'
const APPEARANCE_EVENT = 'pms-appearance-change'

function isTheme(v: unknown): v is ThemeMode {
  return v === 'light' || v === 'warm' || v === 'dark'
}

function isMenuText(v: unknown): v is MenuTextMode {
  return v === 'white' || v === 'black'
}

function isMenuHighlight(v: unknown): v is MenuHighlightMode {
  return v === 'yellow' || v === 'green' || v === 'blue' || v === 'red'
}

export function parseAppearance(raw: unknown): AppearancePrefs | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null
  const src = raw as Record<string, unknown>
  if (!isTheme(src.theme) && !isMenuText(src.menuText) && !isMenuHighlight(src.menuHighlight)) {
    return null
  }
  return {
    theme: isTheme(src.theme) ? src.theme : DEFAULT_APPEARANCE.theme,
    menuText: isMenuText(src.menuText) ? src.menuText : DEFAULT_APPEARANCE.menuText,
    menuHighlight: isMenuHighlight(src.menuHighlight) ? src.menuHighlight : DEFAULT_APPEARANCE.menuHighlight,
  }
}

export function readLocalAppearance(): AppearancePrefs {
  try {
    const saved = localStorage.getItem(STORAGE_KEY)
    if (saved) {
      const parsed = parseAppearance(JSON.parse(saved))
      if (parsed) return parsed
    }
    const legacy = localStorage.getItem(LEGACY_THEME_KEY)
    if (legacy === 'light') return { ...DEFAULT_APPEARANCE, theme: 'light', menuText: 'black' }
    if (legacy === 'warm') return { ...DEFAULT_APPEARANCE, theme: 'warm', menuText: 'black' }
    if (legacy === 'system') {
      const sysDark = window.matchMedia?.('(prefers-color-scheme: dark)').matches
      return { ...DEFAULT_APPEARANCE, theme: sysDark ? 'dark' : 'light', menuText: sysDark ? 'white' : 'black' }
    }
  } catch {
    /* ignore storage errors */
  }
  return { ...DEFAULT_APPEARANCE }
}

export function applyAppearanceDom(prefs: AppearancePrefs) {
  const root = document.documentElement
  root.dataset.theme = prefs.theme
  root.dataset.menuText = prefs.menuText
  root.dataset.menuHighlight = prefs.menuHighlight
}

export function writeLocalAppearance(prefs: AppearancePrefs) {
  applyAppearanceDom(prefs)
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs))
    localStorage.setItem(LEGACY_THEME_KEY, prefs.theme)
  } catch {
    /* ignore storage errors */
  }
  window.dispatchEvent(new CustomEvent<AppearancePrefs>(APPEARANCE_EVENT, { detail: prefs }))
}

export function toggleLightDark() {
  const cur = readLocalAppearance()
  const nextTheme: ThemeMode = cur.theme === 'dark' ? 'light' : 'dark'
  const next: AppearancePrefs = { ...cur, theme: nextTheme }
  writeLocalAppearance(next)
  void api.put('/me/preferences', { appearance: next }).catch(() => {
    /* ignore when signed out */
  })
}

export function useAppearance(): [AppearancePrefs, (patch: Partial<AppearancePrefs>) => void] {
  const me = useMe()
  const qc = useQueryClient()
  const toast = useToast()
  const [prefs, setPrefs] = useState<AppearancePrefs>(readLocalAppearance)

  // Keep DOM and state synced with server-saved preferences once /me loads (e.g. login on another device)
  const serverKey = JSON.stringify(me.data?.preferences?.appearance ?? null)
  useEffect(() => {
    const parsed = parseAppearance(me.data?.preferences?.appearance)
    if (!parsed) return
    applyAppearanceDom(parsed)
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(parsed))
      localStorage.setItem(LEGACY_THEME_KEY, parsed.theme)
    } catch {
      /* ignore */
    }
    setPrefs((cur) =>
      cur.theme === parsed.theme && cur.menuText === parsed.menuText && cur.menuHighlight === parsed.menuHighlight
        ? cur
        : parsed,
    )
  }, [serverKey]) // eslint-disable-line react-hooks/exhaustive-deps

  // Stay synchronized across top-right popover, Settings page, and browser tabs
  useEffect(() => {
    const onCustom = (e: Event) => {
      const next = (e as CustomEvent<AppearancePrefs>).detail
      if (next) setPrefs(next)
    }
    const onStorage = (e: StorageEvent) => {
      if (e.key === STORAGE_KEY || e.key === LEGACY_THEME_KEY || e.key === null) {
        const next = readLocalAppearance()
        applyAppearanceDom(next)
        setPrefs(next)
      }
    }
    window.addEventListener(APPEARANCE_EVENT, onCustom)
    window.addEventListener('storage', onStorage)
    return () => {
      window.removeEventListener(APPEARANCE_EVENT, onCustom)
      window.removeEventListener('storage', onStorage)
    }
  }, [])

  const update = useCallback(
    (patch: Partial<AppearancePrefs>) => {
      const next: AppearancePrefs = { ...readLocalAppearance(), ...patch }
      writeLocalAppearance(next)
      setPrefs(next)
      qc.setQueryData<Me | undefined>(['me'], (old) => {
        if (!old) return old
        return {
          ...old,
          preferences: { ...(old.preferences ?? {}), appearance: next },
        }
      })
      void api.put('/me/preferences', { appearance: next }).catch((e) => {
        toast((e as Error).message)
      })
    },
    [qc, toast],
  )

  return [prefs, update]
}
