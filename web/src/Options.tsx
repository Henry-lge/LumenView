import { type CSSProperties, type ReactNode, useState } from 'react'
import { type AnalysisStore, RiskFields } from './analysis'
import type { SymbolInfo } from './api'
import { fits, flawsOf, look, type Paint, paintNames, themes } from './appearance'
import { useModal } from './away'
import { theme as chart } from './chart/view'
import { Archive, PublicSources } from './data'
import { type DeskStore, useDesk } from './desk'
import { SourcesPage } from './feeds/Page'
import { Icon, type IconName } from './icons'
import { lang } from './lang'
import { type Language, languages } from './language'
import { LicenseText } from './Licenses'
import { useCell } from './live'
import { venue } from './practice/venue'
import { PluginsPage } from './plugins/Page'
import type { PluginStore } from './plugins/store'
import { KeysPage } from './quick/KeysPage'
import { RiskText } from './RiskNotice'
import { AiPage, type useAiAccess } from './remote/Access'
import { NotifyPage } from './notify'
import { w as notifyWords } from './notify/words'
import { Head, OptionHead } from './OptionHead'
import { RulesPage, w as rulesWords } from './rules'
import { t } from './strings'
import { instant } from './trading/ask'

interface Section {
  icon: IconName
  name: string
  /** Size of the window in pixels, as designed. On a small screen it shrinks. */
  size: [width: number, height: number]
  /** Its page is not built yet, so nobody sees it. */
  soon?: true
}

/**
 * The sections in their order. To add a page: take out `soon` here and give
 * the page to `pages` in `Options`. What belongs beside its title goes into
 * `<OptionHead>`, the line at the bottom is a `<footer>` as its last element.
 */
const sections = {
  rules: { icon: 'shield', name: rulesWords.title, size: [1220, 850] },
  trade: { icon: 'arrow-left-right', name: t.options.trade, size: [1090, 680] },
  data: { icon: 'database', name: t.options.data, size: [1090, 770] },
  notify: { icon: 'bell', name: notifyWords.title, size: [1220, 660] },
  look: { icon: 'palette', name: t.appearance.title, size: [1090, 680] },
  keys: { icon: 'keyboard', name: t.options.keys, size: [1220, 760] },
  plugins: { icon: 'puzzle', name: t.options.plugins, size: [1090, 680] },
  ai: { icon: 'bot', name: t.ai.title, size: [1090, 680] },
  about: { icon: 'info', name: t.options.about, size: [1090, 680] },
} satisfies Record<string, Section>
export type OptionPage = keyof typeof sections
const all: Record<OptionPage, Section> = sections

/** The pages there are now, with their names. An AI has its own only where the program lets one in. */
export const optionPages = (ai: boolean) =>
  (Object.keys(all) as OptionPage[]).filter((p) => !all[p].soon && (p !== 'ai' || ai)).map((id) => ({ id, ...all[id] }))

/** `sources` is the page of the data with its other tab in front. */
export type OptionPlace = OptionPage | 'sources'

interface Props {
  first: OptionPlace
  desk: DeskStore
  plugins: PluginStore
  analysis: AnalysisStore
  ai: ReturnType<typeof useAiAccess>
  symbols: Map<string, SymbolInfo>
  /** The symbols of the watchlist. */
  watched: string[]
  onClose: () => void
}

/** Everything that stays set. */
export function Options({ first, desk, plugins, analysis, ai, symbols, watched, onClose }: Props) {
  const box = useModal('[aria-pressed=true]')
  const [page, setPage] = useState<OptionPage>(first === 'sources' ? 'data' : first)
  const [tab, setTab] = useState<DataTab>(first === 'sources' ? 'sources' : 'archive')
  const pages: Partial<Record<OptionPage, ReactNode>> = {
    rules: <RulesPage analysis={analysis} onClose={onClose} />,
    trade: <TradePage desk={desk} analysis={analysis} />,
    data: (
      <>
        <OptionHead>
          <div className="segments data-tabs">{dataTabs.map((x) => <button key={x} aria-pressed={x === tab} onClick={() => setTab(x)}>{t.options.dataTabs[x]}</button>)}</div>
        </OptionHead>
        <div className="page" hidden={tab !== 'archive'}><Archive open={page === 'data' && tab === 'archive'} symbols={symbols} onClose={onClose} /></div>
        <div className="page" hidden={tab !== 'sources'}><SourcesPage symbols={watched}><PublicSources symbols={symbols} /></SourcesPage></div>
      </>
    ),
    look: <LookPage />,
    notify: <NotifyPage desk={desk} open={page === 'notify'} onClose={onClose} />,
    keys: <KeysPage desk={desk} onClose={onClose} />,
    plugins: <PluginsPage store={plugins} desk={desk} analysis={analysis} open={page === 'plugins'} />,
    ai: <AiPage ai={ai} symbols={symbols} tools={desk.tools} onClose={onClose} />,
    about: (
      <div className="scroll">
        <p>{t.options.aboutText}</p>
        <div className="risk-notice"><RiskText /></div>
        <p className="intro">{t.options.aboutLicense}</p>
        <LicenseText />
      </div>
    ),
  }
  const shown = optionPages(ai.access !== null)
  const [width, height] = page === 'data' && tab === 'sources' ? [1220, 800] : all[page].size
  return (
    <dialog ref={box} className="options" aria-label={t.options.title} style={{ '--width': `${width}px`, '--height': `${height}px` } as CSSProperties} onCancel={onClose}>
      <nav aria-label={t.options.title}>
        <h1>{t.options.title}</h1>
        {shown.map((p) => <button key={p.id} aria-pressed={p.id === page} onClick={() => setPage(p.id)}><Icon name={p.icon} />{p.name}</button>)}
      </nav>
      {/* What was typed stays while another page is looked at. */}
      {shown.map((p) => <Page key={p.id} name={p.name} hidden={p.id !== page} onClose={onClose}>{pages[p.id]}</Page>)}
    </dialog>
  )
}

const dataTabs = ['archive', 'sources'] as const
type DataTab = (typeof dataTabs)[number]

function Page({ name, hidden, onClose, children }: { name: string; hidden: boolean; onClose: () => void; children: ReactNode }) {
  const [head, setHead] = useState<HTMLElement | null>(null)
  return (
    <div className="content" hidden={hidden}>
      <header>
        <h2>{name}</h2>
        <div className="tools" ref={setHead} />
        <button className="icon" aria-label={t.closeDialog} title={t.closeDialog} onClick={onClose}><Icon name="x" size={18} /></button>
      </header>
      <div className="page"><Head value={head}>{children}</Head></div>
    </div>
  )
}

function TradePage({ desk, analysis }: { desk: DeskStore; analysis: AnalysisStore }) {
  const { planning } = useDesk(desk)
  const at = useCell(instant)
  const account = useCell(venue.portfolio)
  const row = (name: string, hint: string, on: boolean, set: (on: boolean) => void, off = false) => (
    <label className="option">
      <span>{name}<small>{hint}</small></span>
      <input type="checkbox" role="switch" checked={on} disabled={off} onChange={(e) => set(e.target.checked)} />
    </label>
  )
  return (
    <div className="scroll">
      {row(t.plan.instant, t.plan.instantHint, at, (on) => void instant.choose(on), account === null)}
      {row(t.options.byRisk, t.options.byRiskHint, planning.byRisk, (byRisk) => desk.prefer({ byRisk }))}
      {row(t.options.quick, t.options.quickHint, planning.quick, (quick) => desk.prefer({ quick }))}
      <RiskFields store={analysis} />
      {row(t.journal.inChart, t.journal.inChartHint, planning.trades, (trades) => desk.prefer({ trades }))}
    </div>
  )
}

const words = t.appearance

function LookPage() {
  const { theme, colors } = useCell(look)
  const unsaved = useCell(look.unsaved)
  const [refused, setRefused] = useState(false)
  const [busy, setBusy] = useState(false)
  const own = colors[look.shade]
  const paint = (which: Paint, color: string) => {
    const readable = which !== 'background' || fits(color, chart.text)
    setRefused(!readable)
    if (readable) look.paint(which, color)
  }
  const choose = (x: (typeof themes)[number]) => {
    setRefused(false)
    look.choose(x)
  }
  const speak = async (x: Language) => {
    if (x === lang) return
    // The page loads again, and nobody would see what became of an order.
    if (!venue.canSwitch()) return setBusy(true)
    setBusy(false)
    if (!(await look.speak(x))) return
    // One may have been sent while this was saved.
    if (venue.canSwitch()) location.reload()
    else setBusy(true)
  }
  return (
    <div className="scroll">
      <div className="option">
        <span>{words.language}<small>{words.languageHint}</small></span>
        <div className="segments themes">
          {(Object.keys(languages) as Language[]).map((x) => <button key={x} lang={x} aria-pressed={x === lang} onClick={() => void speak(x)}>{languages[x]}</button>)}
        </div>
      </div>
      {busy && <p className="error" role="alert">{words.notNow}</p>}
      <div className="option">
        <span>{words.theme}</span>
        <div className="segments themes">
          {themes.map((x) => <button key={x} aria-pressed={x === theme} onClick={() => choose(x)}>{words.themes[x]}</button>)}
        </div>
      </div>
      <h3>{words.colors}</h3>
      <p className="hint">{words.colorsHint}</p>
      {paintNames.map((p) => (
        <div className="option" key={p}>
          <span>{words.paints[p]}</span>
          {own[p] && <button className="link" aria-label={words.resetOne(words.paints[p])} onClick={() => look.paint(p, null)}>{words.reset}</button>}
          <input type="color" aria-label={words.paints[p]} value={look.colorOf(p)} onChange={(e) => paint(p, e.target.value)} />
        </div>
      ))}
      {refused && <p className="error" role="alert">{words.unreadable}</p>}
      {flawsOf(chart).some((f) => f !== 'numbers') && <p className="hint" role="status">{words.hardToSee}</p>}
      {unsaved && <p className="error" role="alert">{words.unsaved}</p>}
    </div>
  )
}
