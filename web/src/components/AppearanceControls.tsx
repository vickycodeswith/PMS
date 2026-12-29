import {
  MENU_HIGHLIGHT_OPTIONS,
  MENU_TEXT_OPTIONS,
  THEME_OPTIONS,
  useAppearance,
} from '../appearance'

export function AppearanceControls({ compact = false }: { compact?: boolean }) {
  const [prefs, update] = useAppearance()

  return (
    <div className={`ap-controls ${compact ? 'ap-controls-compact' : ''}`}>
      <div className="ap-group">
        <span className="ap-label" id={compact ? 'ap-pop-theme' : 'ap-st-theme'}>Theme</span>
        <div
          className="ap-seg ap-seg-3"
          role="radiogroup"
          aria-labelledby={compact ? 'ap-pop-theme' : 'ap-st-theme'}
        >
          {THEME_OPTIONS.map((opt) => {
            const active = prefs.theme === opt.id
            return (
              <button
                key={opt.id}
                type="button"
                role="radio"
                aria-checked={active}
                className={`ap-opt ${active ? 'active' : ''}`}
                onClick={() => update({ theme: opt.id })}
              >
                <span className="ap-dot" style={{ background: opt.dot }} aria-hidden />
                <span>{opt.label}</span>
              </button>
            )
          })}
        </div>
      </div>

      <div className="ap-group">
        <span className="ap-label" id={compact ? 'ap-pop-mtext' : 'ap-st-mtext'}>Menu Text</span>
        <div
          className="ap-seg ap-seg-2"
          role="radiogroup"
          aria-labelledby={compact ? 'ap-pop-mtext' : 'ap-st-mtext'}
        >
          {MENU_TEXT_OPTIONS.map((opt) => {
            const active = prefs.menuText === opt.id
            return (
              <button
                key={opt.id}
                type="button"
                role="radio"
                aria-checked={active}
                className={`ap-opt ${active ? 'active' : ''}`}
                onClick={() => update({ menuText: opt.id })}
              >
                <span className="ap-dot" style={{ background: opt.dot }} aria-hidden />
                <span>{opt.label}</span>
              </button>
            )
          })}
        </div>
      </div>

      <div className="ap-group">
        <span className="ap-label" id={compact ? 'ap-pop-mhl' : 'ap-st-mhl'}>Menu Highlight</span>
        <div
          className="ap-seg ap-seg-4"
          role="radiogroup"
          aria-labelledby={compact ? 'ap-pop-mhl' : 'ap-st-mhl'}
        >
          {MENU_HIGHLIGHT_OPTIONS.map((opt) => {
            const active = prefs.menuHighlight === opt.id
            return (
              <button
                key={opt.id}
                type="button"
                role="radio"
                aria-checked={active}
                className={`ap-opt ${active ? 'active' : ''}`}
                onClick={() => update({ menuHighlight: opt.id })}
              >
                <span className="ap-dot" style={{ background: opt.dot }} aria-hidden />
                <span>{opt.label}</span>
              </button>
            )
          })}
        </div>
      </div>
    </div>
  )
}
