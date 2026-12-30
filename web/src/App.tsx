import { useEffect, useState } from 'react'
import { api, type EnvHint, type Settings } from './api'
import { live, useCell } from './live'
import { look } from './appearance'
import { Login } from './Login'
import { t } from './strings'
import { instant } from './trading/ask'
import { Workspace } from './Workspace'

export function App() {
  const state = useCell(live.state)
  const link = useCell(live.link)
  // Some components pick a colour that suits the theme.
  useCell(look)
  const [settings, setSettings] = useState<Settings | null>(null)
  const [env, setEnv] = useState<EnvHint | null>(null)
  const loggedIn = state !== null && state.phase !== 'loggedOut' && state.phase !== 'connecting'

  useEffect(() => {
    if (link === 'ok') {
      api.state().then(
        (s) => {
          setSettings(s.settings)
          instant.load(s.settings.confirmFreeAccounts ?? [])
          setEnv(s.env ?? null)
        },
        () => {},
      )
    }
  }, [link, loggedIn])

  if (link === 'session' || (link === 'gone' && !state)) {
    return (
      <main className="notice">
        <h1>{link === 'session' ? t.sessionTitle : t.programGone}</h1>
        {link === 'session' && <p>{t.sessionText}</p>}
      </main>
    )
  }
  if (!state || !settings) return null
  return (
    <div className="app">
      {state.simulation && <div className="simulation">{t.simulation}</div>}
      {link === 'gone' && <div className="banner bad" role="alert">{t.programGone}</div>}
      {env?.openPermissions && <PermissionHint />}
      {loggedIn ? (
        <Workspace key={state.server} state={state} settings={settings} />
      ) : (
        <Login state={state} lastServer={env?.server ?? settings.server} envProblem={env?.problem ?? false} />
      )}
    </div>
  )
}

/** Shown until it is dismissed, once per start of the program. */
function PermissionHint() {
  const [open, setOpen] = useState(() => !sessionStorage.getItem('envPermissions'))
  if (!open) return null
  return (
    <div className="banner" role="status">
      <span>{t.envPermissions} <code>{t.envPermissionsFix}</code></span>
      <button
        onClick={() => {
          sessionStorage.setItem('envPermissions', 'seen')
          setOpen(false)
        }}
      >
        {t.dismiss}
      </button>
    </div>
  )
}
