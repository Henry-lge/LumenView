import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import type { AnalysisStore } from '../analysis'
import { addCard, allViews, bringCard, dropCard, openView, type PluginCard } from '../analysis/views'
import { useDesk } from '../desk'
import { number } from '../pine/numbers'
import { Icon } from '../icons'
import { OptionHead } from '../OptionHead'
import { Row } from '../pine/Settings'
import type { InputSpec } from '../pine/protocol'
import type { DeskStore } from '../desk'
import { AllowDialog } from './Allow'
import { newPlugin } from './head'
import { SourceDialog } from './Source'
import { defaultsOf, type PluginStore } from './store'
import type { Field, Plugin } from './types'
import { explain, w } from './words'

export const guide = 'https://github.com/Henry-lge/lumenview-plugins#readme'

const specOf = (f: Field): InputSpec => ({
  key: f.key, title: f.title || f.key, defval: f.default, type: typeof f.default === 'boolean' ? 'bool' : typeof f.default === 'number' ? 'float' : 'string',
  ...(f.min !== undefined && { min: f.min }), ...(f.max !== undefined && { max: f.max }),
})

interface Opened { title: string; source: string; line: number; own: boolean }

/** The plugins on this computer. Only the user can add them and let them run. */
export function PluginsPage({ store, desk, analysis, open }: { store: PluginStore; desk: DeskStore; analysis: AnalysisStore; open: boolean }) {
  const { sandbox, folder, plugins, problem } = useSyncExternalStore(store.subscribe, store.snapshot)
  const { installed } = useDesk(desk)
  const [asked, setAsked] = useState<Plugin | null>(null)
  const [opened, setOpened] = useState<Opened | null>(null)
  const [more, setMore] = useState<string | null>(null)
  const [refused, setRefused] = useState<string | null>(null)
  const [copied, setCopied] = useState(false)
  const file = useRef<HTMLInputElement>(null)
  useEffect(() => { if (open) void store.load() }, [open, store])
  const attempt = (what: Promise<unknown>) => {
    setRefused(null)
    what.catch((err: unknown) => setRefused(explain(err)))
  }
  const load = async (picked: File) => {
    if (picked.size > 256 << 10) return setRefused(w.errors.tooLarge!)
    const plugin = await store.add(await picked.text())
    if (sandbox?.state === 'ready') setAsked(store.find(plugin.id) ?? plugin)
  }
  const edit = async (p: Plugin, line = 0) => setOpened({ title: p.manifest?.title ?? p.id, source: await store.source(p.id), line, own: true })
  return (
    <>
      <OptionHead>
        <input ref={file} type="file" accept=".py" hidden onChange={(e) => { const x = e.target.files?.[0]; e.target.value = ''; if (x) attempt(load(x)) }} />
        <button className="second small" onClick={() => file.current!.click()}>{w.fromFile}</button>
        <button className="primary small" onClick={() => setOpened({ title: w.create, source: newPlugin(w.newTitle, plugins.map((p) => p.id)), line: 0, own: false })}>{w.create}</button>
      </OptionHead>
      <div className="plugins">
        <p className="hint">{w.intro}</p>
        {sandbox && sandbox.state !== 'ready' && <p className="note warn"><Icon name="triangle-alert" />{w.sandbox[sandbox.state]}</p>}
        {(refused ?? problem) && <p className="error" role="alert">{refused ?? problem}</p>}
        {plugins.length === 0 && !problem && <p className="hint">{sandbox ? w.none : w.loading}</p>}
        <ul>
          {plugins.map((p) => (
            <One key={p.id} store={store} desk={desk} analysis={analysis} plugin={p} version={installed[p.id]?.version} more={more === p.id} canRun={sandbox?.state === 'ready'} attempt={attempt}
              onMore={() => setMore(more === p.id ? null : p.id)} onAsk={() => setAsked(p)} onEdit={(line) => attempt(edit(p, line))} />
          ))}
        </ul>
      </div>
      <footer>
        {folder && <button className="link" title={folder} onClick={() => void navigator.clipboard.writeText(folder).then(() => setCopied(true), () => setRefused(folder))}><Icon name="folder-open" size={15} />{copied ? w.folderCopied : w.folder}</button>}
        <a className="link" href={guide} target="_blank" rel="noreferrer"><Icon name="book-open" size={15} />{w.guide}</a>
        <span className="space" />
        {sandbox?.state === 'ready' && <span className="hint">{w.python(sandbox.python)}</span>}
      </footer>
      {asked?.manifest && (
        <AllowDialog kind="turnOn" of={asked.manifest} onClose={() => setAsked(null)} onAllow={async (rights) => {
          await store.allow(asked.id, asked.hash!, rights)
          if (asked.manifest!.card) analysis.arrange((v) => bringCard(v, `plugin:${asked.id}`))
        }}
          onSource={() => attempt(store.source(asked.id).then((source) => setOpened({ title: asked.manifest!.title, source, line: 0, own: false })))} />
      )}
      {opened && (
        <SourceDialog key={opened.title} title={opened.title} source={opened.source} line={opened.line} onClose={() => setOpened(null)}
          {...(!asked && { onSave: async (source: string) => void (await store.add(source)) })} />
      )}
    </>
  )
}

interface OneProps {
  store: PluginStore
  desk: DeskStore
  analysis: AnalysisStore
  plugin: Plugin
  /** The one from the marketplace. */
  version?: string
  more: boolean
  canRun: boolean
  attempt: (what: Promise<unknown>) => void
  onMore: () => void
  onAsk: () => void
  onEdit: (line: number) => void
}

function One({ store, desk, analysis, plugin: p, version, more, canRun, attempt, onMore, onAsk, onEdit }: OneProps) {
  const { placed, active, scene } = useDesk(desk)
  const { views } = useSyncExternalStore(analysis.subscribe, analysis.snapshot)
  const [sure, setSure] = useState(false)
  const card: PluginCard = `plugin:${p.id}`
  const shown = allViews(views).some((v) => v.cards.includes(card))
  const name = p.manifest?.title ?? p.id
  const state = p.state === 'on' ? store.stateOf(p.id) : null
  const failed = state?.kind === 'error' ? state : null
  const [mark, text] = p.state === 'unreadable' ? ['bad', w.unreadable] : p.state === 'changed' ? ['wait', w.changed] : p.state === 'off' ? ['', w.off]
    : failed ? ['bad', w.failed(failed.line)] : state?.kind === 'ready' ? ['good', w.runs(number(Math.round(state.ms)))] : state ? ['good', w.waiting] : ['', w.idle]
  const here = placed.find((x) => x.plugin === p.id && x.chart === active)
  return (
    <li className={failed ? 'failed' : ''}>
      <div className="line">
        <i className={mark} />
        <p><b>{name}</b><small>{version ? w.fromMarket(version) : w.own(`${p.id}.py`)}</small></p>
        <span className={`state ${mark}`}>{text}</span>
        <span className="rights">{p.manifest && [...p.manifest.rights.map((r) => w.can[r]), p.manifest.draws && w.draws, p.manifest.card && w.card].filter(Boolean).join(', ')}</span>
        <button className="icon" aria-expanded={more} aria-label={w.settings(name)} title={w.settings(name)} onClick={onMore}><Icon name="settings" size={15} /></button>
        <input type="checkbox" role="switch" aria-label={w.toggle(name)} checked={p.state === 'on'} disabled={p.state === 'unreadable' || (!canRun && p.state !== 'on')}
          onChange={() => (p.state === 'on' ? attempt(store.turnOff(p.id)) : onAsk())} />
      </div>
      {failed && <Failure store={store} id={p.id} line={failed.line} message={failed.message} onEdit={() => onEdit(failed.line)} />}
      {more && (
        <div className="more">
          {p.manifest?.about && <p>{p.manifest.about}</p>}
          <label className="switch"><span>{w.inChart(scene.charts.find((c) => c.id === active)?.symbol ?? '')}</span>
            <input type="checkbox" role="switch" checked={here !== undefined} onChange={() => (here ? store.take(here.id) : store.place(p.id, active))} />
          </label>
          {p.manifest?.card && (
            <label className="switch"><span>{w.cardIn}</span>
              <input type="checkbox" role="switch" checked={shown} onChange={() => analysis.arrange((v) => (shown ? dropCard(v, card) : addCard(v, openView(v).id, card)))} />
            </label>
          )}
          {here && p.manifest?.inputs.map((f) => (
            <Row key={f.key} spec={specOf(f)} value={here.inputs[f.key] ?? defaultsOf(p.manifest!)[f.key]!}
              set={(value) => store.configure(here.id, { inputs: { ...here.inputs, [f.key]: value } })} />
          ))}
          <p className="actions">
            {p.state !== 'unreadable' && !failed && <button className="second small" onClick={() => onEdit(0)}>{w.edit}</button>}
            <button className="link delete" onBlur={() => setSure(false)} onClick={() => (sure ? attempt(store.remove(p.id).then(() => analysis.arrange((v) => dropCard(v, card)))) : setSure(true))}>{sure ? w.removeSure : w.remove}</button>
          </p>
        </div>
      )}
    </li>
  )
}

/** Which line it was, and what Python says to it. */
function Failure({ store, id, line, message, onEdit }: { store: PluginStore; id: string; line: number; message: string; onEdit: () => void }) {
  const [text, setText] = useState('')
  useEffect(() => {
    let current = true
    if (line > 0) store.source(id).then((s) => current && setText(s.split('\n')[line - 1]?.trim() ?? ''), () => {})
    return () => void (current = false)
  }, [store, id, line])
  return (
    <div className="failure">
      <pre>{text && <><span>{line}</span>  {text}{'\n'}</>}<b>{message}</b></pre>
      <p className="actions"><button className="second small" onClick={onEdit}>{w.edit}</button><button className="second small" onClick={() => store.restart(id)}>{w.restart}</button><span className="hint">{w.stands}</span></p>
    </div>
  )
}
