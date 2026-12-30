import { useEffect, useRef, useState, type ComponentProps } from 'react'
import { createPortal } from 'react-dom'
import { ChartGrid } from './ChartGrid'
import { chartsIn, type Extra, useDesk } from './desk'
import { timeframes } from './feed'
import { GridIcon, order } from './LayoutMenu'
import { t } from './strings'
import { AccountChip } from './trading/Money'

let leaving = false
// The windows go with the page, but they stay a part of its layout.
addEventListener('pagehide', () => void (leaving = true))
addEventListener('pageshow', () => void (leaving = false))

/** The desktop program closes its windows itself, see `crates/desktop/src/lib.rs`. */
function shut(own: Window) {
  if ('__TAURI_INTERNALS__' in window) own.location.href = `${location.origin}/closed`
  else own.close()
}

/** An empty page looks like this one once its styles and its font are there. */
async function dress(page: Document) {
  page.documentElement.lang = document.documentElement.lang
  const sheets = [...document.querySelectorAll<HTMLElement>('link[rel=stylesheet], style')].map((from) => {
    const copy = page.importNode(from, true)
    if (copy.tagName !== 'LINK') return void page.head.append(copy)
    ;(copy as HTMLLinkElement).href = (from as HTMLLinkElement).href
    return new Promise((done) => {
      copy.onload = copy.onerror = done
      page.head.append(copy)
    })
  })
  await Promise.all(sheets)
  await page.fonts.load('12px Inter').catch(() => {})
}

/** Light or dark, as the page of the program is now. */
function follow(page: Document) {
  const [from, to] = [document.documentElement, page.documentElement]
  const copy = () => {
    for (const { name } of [...to.attributes]) if (!from.hasAttribute(name)) to.removeAttribute(name)
    for (const { name, value } of [...from.attributes]) to.setAttribute(name, value)
  }
  copy()
  const watcher = new MutationObserver(copy)
  watcher.observe(from, { attributes: true })
  return () => watcher.disconnect()
}

type Props = Omit<ComponentProps<typeof ChartGrid>, 'window'> & { window: Extra }

/**
 * Charts in a window of their own, for another screen. It is a part of this
 * page, so there is still only one account, one plan and one set of alarms.
 */
export function ExtraWindow({ window: extra, store, ...rest }: Props) {
  const { scene, active, times } = useDesk(store)
  const [body, setBody] = useState<HTMLElement | null>(null)
  const [blocked, setBlocked] = useState(false)
  const [tries, setTries] = useState(0)
  const { id } = extra
  const first = useRef(extra.bounds)

  useEffect(() => {
    const { left, top, width, height } = first.current ?? { left: screenX + 60, top: screenY + 60, width: 1000, height: 700 }
    const own = open('', '', `popup,left=${left},top=${top},width=${width},height=${height}`)
    setBlocked(!own)
    if (!own) return
    let current = true
    const page = own.document
    const unfollow = follow(page)
    void dress(page).then(() => current && setBody(page.body))
    const closed = () => {
      if (current && !leaving) store.closeWindow(id)
    }
    const look = setInterval(() => {
      if (own.closed) return closed()
      store.placeWindow(id, { left: own.screenX, top: own.screenY, width: own.innerWidth, height: own.innerHeight })
    }, 1000)
    const end = () => shut(own)
    own.addEventListener('pagehide', closed)
    addEventListener('pagehide', end)
    return () => {
      current = false
      clearInterval(look)
      unfollow()
      removeEventListener('pagehide', end)
      setBody(null)
      if (!own.closed) end()
    }
  }, [id, store, tries])

  const own = chartsIn(scene, extra)
  const chosen = own.find((c) => c.id === active) ?? own[0]!
  const title = `${own.map((c) => `${c.symbol} ${c.timeframe}`).join(', ')} · ${t.appName}`
  useEffect(() => {
    if (body) body.ownerDocument.title = title
  }, [body, title])

  if (blocked) {
    return (
      <p className="window-blocked" role="alert">
        {t.layout.windowBlocked}
        <button className="second" onClick={() => setTries(tries + 1)}>{t.layout.windowOpen}</button>
        <button className="second" onClick={() => store.closeWindow(id)}>{t.layout.windowRemove}</button>
      </p>
    )
  }
  return body && createPortal(
    <div className="app extra">
      <header className="extra-bar">
        <nav aria-label={t.timeframes}>
          {[...timeframes.map((x) => x.name), ...times.frames].map((tf) => (
            <button key={tf} aria-pressed={tf === chosen.timeframe} onClick={() => { store.activate(chosen.id); store.show({ timeframe: tf }) }}>{tf}</button>
          ))}
        </nav>
        <span className="space" />
        <AccountChip />
        <div className="grids">
          {order.map((grid) => <button key={grid} aria-pressed={grid === extra.grid} aria-label={t.layout.grids[grid]} title={t.layout.grids[grid]} onClick={() => store.setGrid(grid, id)}><GridIcon grid={grid} /></button>)}
        </div>
      </header>
      <ChartGrid {...rest} store={store} window={extra} />
    </div>,
    body,
  )
}
