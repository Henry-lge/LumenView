import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import type { AnalysisStore } from '../analysis'
import { addView, bringCard, mostOwn, setCards } from '../analysis/views'
import { api } from '../api'
import { type DeskStore, useDesk } from '../desk'
import { Icon } from '../icons'
import { lang, locale } from '../lang'
import { usePine, type PineStore } from '../pine/store'
import { AllowDialog } from '../plugins/Allow'
import { headOf } from '../plugins/head'
import type { Installed } from '../plugins/placed'
import { SourceDialog } from '../plugins/Source'
import type { PluginStore } from '../plugins/store'
import { explain } from '../plugins/words'
import { isNewer, type Part, partOf, parts, searched } from './find'
import { readTemplate, readView } from './shared'
import type { Entry, Offers } from './types'
import { w } from './words'

export const home = 'https://github.com/Henry-lge/lumenview-plugins'

const problems = w.errors as Record<string, string>
const why = (err: unknown) => problems[(err as { code?: string } | null)?.code ?? ''] ?? (err instanceof Refused ? err.message : explain(err))
class Refused extends Error {}

const kindOf = (e: Entry) => w.kind[e.kind] + (e.count ? `, ${(e.kind === 'view' ? w.cards : w.indicatorsIn)(e.count)}` : '')

const dateOf = (date: string) => {
  const at = new Date(`${date}T00:00:00Z`)
  return Number.isNaN(at.getTime()) ? date : at.toLocaleDateString(locale, { timeZone: 'UTC' })
}

/**
 * What others wrote, below the tabs of the library: the search, the lists, one
 * entry in full and the line at the bottom. Fills the height it is given.
 */
export function Market({ desk, pine, plugins, analysis }: { desk: DeskStore; pine: PineStore; plugins: PluginStore; analysis: AnalysisStore }) {
  const [offers, setOffers] = useState<Offers | null>(null)
  const { installed: saved } = useDesk(desk)
  const { scripts, templates } = usePine(pine)
  const { views } = useSyncExternalStore(analysis.subscribe, analysis.snapshot)
  const { plugins: here, sandbox } = useSyncExternalStore(plugins.subscribe, plugins.snapshot)
  const [part, setPart] = useState<Part>('all')
  const [query, setQuery] = useState('')
  const [chosen, setChosen] = useState<string | null>(null)
  const [asked, setAsked] = useState<{ entry: Entry; source: string } | null>(null)
  const [reading, setReading] = useState<{ title: string; source: string } | null>(null)
  const [problem, setProblem] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const load = useCallback(() => {
    setOffers(null)
    api.market().then(setOffers, () => setOffers({ failed: true, entries: [] }))
  }, [])
  useEffect(() => {
    load()
    void plugins.load()
  }, [load, plugins])

  // Something can have been deleted elsewhere.
  const installed = useMemo<Installed>(
    () => Object.fromEntries(Object.entries(saved).filter(([id, x]) =>
      (x.made ? [...views.own, ...templates].some((m) => m.id === x.made) : x.script ? scripts.some((s) => s.id === x.script) : here.some((p) => p.id === id)))),
    [saved, scripts, here, views.own, templates],
  )
  const all = offers?.entries ?? []
  // A search looks everywhere, whatever is chosen on the left.
  const searching = query.trim() !== ''
  const found = searching ? searched(all, query) : partOf(all, part, installed)
  const entry = found.find((e) => e.id === chosen) ?? found[0]

  const attempt = async (what: () => Promise<void>) => {
    setProblem(null)
    setBusy(true)
    try {
      await what()
    } catch (err) {
      setProblem(why(err))
    }
    setBusy(false)
  }
  const read = async (e: Entry) => api.marketRead(e.id, e.version)
  const install = (e: Entry) => attempt(async () => {
    const source = await read(e)
    if (e.kind === 'plugin') {
      if (headOf(source)?.id !== e.id) throw new Refused(w.errors.wrongId)
      if (!installed[e.id] && here.some((p) => p.id === e.id)) throw new Refused(w.errors.ownId)
      return setAsked({ entry: e, source })
    }
    if (e.kind === 'view') {
      const cards = readView(source)
      if (cards?.length !== e.count) throw new Refused(w.errors.content)
      const old = installed[e.id]?.made
      if (!old && analysis.snapshot().views.own.length >= mostOwn) throw new Refused(w.errors.fullViews)
      const made = old ?? crypto.randomUUID()
      // The page stays as it is until the user opens the new view.
      analysis.arrange((v) => ({ ...setCards(old ? v : addView(v, made, e.title), made, cards!), view: v.view }))
      return desk.setInstalled(e.id, { version: e.version, made })
    }
    if (e.kind === 'template') {
      const content = readTemplate(source)
      if (!content || content.own.length + content.items.length !== e.count) throw new Refused(w.errors.content)
      return desk.setInstalled(e.id, { version: e.version, made: pine.shareTemplate(e.title, content, installed[e.id]?.made) })
    }
    const old = installed[e.id]?.script
    const script = scripts.find((s) => s.id === old)
    if (script) pine.write(script.id, script.name, source)
    desk.setInstalled(e.id, { version: e.version, script: script?.id ?? pine.keep(e.title, source) })
  })
  const has = entry && installed[entry.id]
  const old = has && isNewer(entry.version, has.version)
  return (
    <div className="market">
      <label className="find">
        <Icon name="search" />
        <input autoFocus value={query} placeholder={w.find} aria-label={w.find} spellCheck={false} autoComplete="off" onChange={(e) => { setQuery(e.target.value); setProblem(null) }} />
      </label>
      <div className="body">
        <nav aria-label={w.kinds}>
          {parts.map((p) => (
            <button key={p} className={p} aria-pressed={!searching && p === part} onClick={() => { setPart(p); setQuery(''); setProblem(null) }}>{w[p]}<span>{partOf(all, p, installed).length}</span></button>
          ))}
        </nav>
        <div className="list">
          {offers === null && <p className="hint">{w.loading}</p>}
          {offers?.failed && <p className="hint" role="alert">{w.failed} <button className="link" onClick={load}>{w.again}</button></p>}
          {offers && !offers.failed && found.length === 0 && <p className="hint">{searching ? w.nothing : w.empty}</p>}
          <ul>
            {found.map((e) => (
              <li key={e.id}>
                <button aria-pressed={e === entry} onClick={() => { setChosen(e.id); setProblem(null) }}>
                  <span><b>{e.title}</b><small>{w.by(kindOf(e), e.author)}</small></span>
                  <em>{e.license}</em>
                  {installed[e.id] ? <i><Icon name="check" size={14} />{w.installed}</i> : <Icon name="plus" size={17} />}
                </button>
              </li>
            ))}
          </ul>
        </div>
        {entry && (
          <section aria-label={entry.title}>
            <div><h2>{entry.title}</h2><small>{w.by(kindOf(entry), entry.author)}</small></div>
            <p>{entry.about[lang]}</p>
            <dl>
              <div><dt>{w.version}</dt><dd>{entry.version}, {dateOf(entry.date)}</dd></div>
              <div><dt>{w.license}</dt><dd>{entry.license}</dd></div>
              <div><dt>{w.sourceText}</dt><dd>{w.open}</dd></div>
              {entry.rights.length > 0 && <div><dt>{w.needs}</dt><dd>{entry.rights.map((r) => w.rights[r]).join(', ')}</dd></div>}
            </dl>
            <p className="note warn"><Icon name="triangle-alert" />{w.foreign}</p>
            {has && !old && <p className="hint">{w[({ plugin: 'wherePlugin', view: 'whereView', template: 'whereTemplate', indicator: 'whereScript', strategy: 'whereScript' } as const)[entry.kind]]}</p>}
            {problem && <p className="error" role="alert">{problem}</p>}
            <span className="space" />
            <button className="primary" disabled={busy || (has && !old)} onClick={() => void install(entry)}>{old ? w.update : has ? w.isInstalled : entry.kind === 'plugin' ? w.install : w.installPine}</button>
            <p className="links">
              <button className="link" onClick={() => void attempt(async () => setReading({ title: entry.title, source: await read(entry) }))}>{w.source}</button>
              <a href={`${home}/issues/new?title=${encodeURIComponent(`${entry.id} ${entry.version}`)}`} target="_blank" rel="noreferrer">{w.report}</a>
            </p>
          </section>
        )}
      </div>
      <footer><span>{w.free}</span><a className="link" href={`${home}#readme`} target="_blank" rel="noreferrer">{w.publish}</a></footer>
      {asked && (
        <AllowDialog
          kind={installed[asked.entry.id] ? 'update' : 'install'} of={{ ...headOf(asked.source), ...asked.entry }} {...(installed[asked.entry.id] && { before: plugins.find(asked.entry.id)?.allowed ?? [] })}
          onSource={() => setReading({ title: asked.entry.title, source: asked.source })} onClose={() => setAsked(null)}
          onAllow={async (rights) => {
            const added = await plugins.add(asked.source)
            desk.setInstalled(asked.entry.id, { version: asked.entry.version })
            // Without a sandbox it is there, but nothing runs.
            if (sandbox?.state !== 'ready') return
            await plugins.allow(added.id, added.hash!, rights)
            if (added.manifest?.card) analysis.arrange((v) => bringCard(v, `plugin:${added.id}`))
          }}
        />
      )}
      {reading && <SourceDialog title={reading.title} source={reading.source} onClose={() => setReading(null)} />}
    </div>
  )
}
