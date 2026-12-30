import { api, codeOf } from './api'
import { languageOf } from './language'
import './fonts.css'
import './styles.css'

async function start() {
  // The program opens this page with a code that works once. Take it out
  // of the address bar and the history right away.
  const code = new URLSearchParams(location.hash.slice(1)).get('start')
  if (code) {
    history.replaceState(null, '', '/')
    try {
      await api.session(code)
    } catch {
      // Used already: a cookie from before may still be valid.
    }
  }
  const got = await api.state().catch((err) => (codeOf(err) === 'session' ? 'session' as const : 'gone' as const))
  // Everything with texts loads after this.
  document.documentElement.lang = languageOf(typeof got === 'string' ? null : got.settings.appearance)
  const { begin } = await import('./begin')
  await begin(got)
}

void start()
