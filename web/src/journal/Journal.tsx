import { locale } from '../lang'
import { useEffect, useRef, useState } from 'react'
import { Drop } from '../analysis/Drop'
import { type AnalysisStore, hoursInUse, tagsInUse } from '../analysis/store'
import { api, type SymbolInfo } from '../api'
import { type DeskStore, useDesk } from '../desk'
import { lots, money, price, signed, withPercent } from '../format'
import { Icon } from '../icons'
import { live, useCell } from '../live'
import { statsOf } from '../practice/stats'
import { type Mode, venue } from '../practice/venue'
import { save } from '../share'
import { t } from '../strings'
import { exported } from './export'
import { LimitsDialog } from './LimitsDialog'
import { journal } from './store'
import { allTags, mostOwn, ownTag } from './tags'
import { tagName } from './tagWords'
import { type Group, groupsOf, type Trade, tradesOfClosed } from './trades'
import { words } from './words'

const w = t.journal
const spans = [7, 30, 90, 366] as const
const sources: Mode[] = ['broker', 'paper', 'replay']
/** Fewer trades than this prove little. */
const enough = 30
const day = 86_400_000
const at = (time: number) => new Date(time).toLocaleString(locale, { timeZone: 'UTC', day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' })
const share = (won: number | null) => (won === null ? '–' : withPercent(String(Math.round(won * 100))))
const color = (x: number) => (x > 0 ? 'up' : x < 0 ? 'down' : '')
const isOwn = (tag: string) => !(allTags as readonly string[]).includes(tag)

type By = 'tag' | 'symbol' | 'weekday'
interface Only { by: By; key: string }

/** What was traded, how it went, and what the user thinks of it. */
export function Journal({ desk, analysis, symbols }: { desk: DeskStore; analysis: AnalysisStore; symbols: Map<string, SymbolInfo> }) {
  const real = useCell(journal.real)
  const failed = useCell(journal.failed)
  const entries = useCell(journal.entries)
  // Some tags are sessions, others have limits.
  useCell(hoursInUse)
  useCell(tagsInUse)
  const [limiting, setLimiting] = useState(false)
  // The accounts of the window change with it.
  useCell(venue.portfolio)
  const account = useCell(live.portfolio)
  const mode = useCell(venue.mode)
  const offset = useCell(live.state)?.clockOffset ?? 0
  const { planning } = useDesk(desk)
  const [picked, setPicked] = useState<Mode | null>(null)
  const [span, setSpan] = useState<number>(30)
  const [only, setOnly] = useState<Only | null>(null)
  const [chosen, setChosen] = useState<string | null>(null)
  const source = picked ?? mode
  const broker = source === 'broker'
  const book = broker ? null : venue.closedOf(source)
  const trades = broker ? real : tradesOfClosed(book?.closed ?? [])
  const currency = (broker ? account?.currency : book?.currency) ?? ''

  const now = Date.now() + offset * 1000
  // A replay has a clock of its own.
  const inTime = (trades ?? []).filter((x) => source === 'replay' || x.closeTime >= now - span * day)
  // What is still open in part has no result yet.
  const done = inTime.filter((x) => !x.open)
  const tags = journal.tagger(trades ?? [], broker)
  const groups: Record<By, Group[]> = { tag: groupsOf(done, 'tag', journal.utc, tags), symbol: groupsOf(done, 'symbol', journal.utc), weekday: groupsOf(done, 'weekday', journal.utc) }
  const nameOf = ({ by, key }: Only) => (by === 'symbol' ? key : by === 'tag' ? tagName(key) : key === 'unknown' ? w.unknown : w.weekdays[Number(key)]!)
  const group = only && groups[only.by].find((g) => g.key === only.key)
  const fits = (x: Trade) => !only || (only.by === 'tag' ? tags(x).includes(only.key) : only.by === 'symbol' ? x.symbol === only.key : Boolean(group?.trades.includes(x)))
  const shown = inTime.filter(fits).toReversed()
  const own = statsOf(only ? (group?.trades ?? []) : done)
  const rest = only && statsOf(done.filter((x) => !group?.trades.includes(x)))
  const often = groups.tag.toSorted((a, b) => b.trades.length - a.trades.length).slice(0, 4).map((g) => g.key)
  const chips = only?.by === 'tag' && !often.includes(only.key) ? [...often.slice(0, 3), only.key] : often
  const trade = shown.find((x) => x.position === chosen)
  const pick = (next: Only) => setOnly(only?.by === next.by && only.key === next.key ? null : next)

  const list = (by: By, title: string, close: () => void) => groups[by].length > 0 && (
    <>
      <hr /><h2>{title}</h2>
      {groups[by].map((g) => {
        const s = statsOf(g.trades)
        return (
          <button key={g.key} aria-current={(only?.by === by && only.key === g.key) || undefined} onClick={() => { setOnly({ by, key: g.key }); close() }}>
            <span>{nameOf({ by, key: g.key })}</span><small>{w.count(s.trades)}, {share(s.won)}</small><b className={color(s.profit)}>{signed(s.profit, currency)}</b>
          </button>
        )
      })}
    </>
  )
  const file = (format: 'csv' | 'json') => save(
    new Blob([exported(shown.toReversed(), format, { entries: broker ? entries : null, tags, currency })], { type: format === 'csv' ? 'text/csv' : 'application/json' }),
    `lumenview_journal_${new Date(now).toISOString().slice(0, 10)}.${format}`,
  )
  return (
    <div className="journal">
      {limiting && <LimitsDialog store={analysis} onClose={() => setLimiting(false)} />}
      <div className="tools">
        <div className="segments" role="group" aria-label={words.source}>{sources.map((s) => <button key={s} aria-pressed={s === source} onClick={() => { setPicked(s); setOnly(null); setChosen(null) }}>{words.sources[s]}</button>)}</div>
        <select aria-label={w.span} value={span} disabled={source === 'replay'} onChange={(e) => { setSpan(Number(e.target.value)); setOnly(null) }}>{spans.map((d) => <option key={d} value={d}>{w.spans[d]}</option>)}</select>
        <div className="chips">{chips.map((key) => <button key={key} aria-pressed={only?.by === 'tag' && only.key === key} onClick={() => pick({ by: 'tag', key })}>{tagName(key)}</button>)}</div>
        <Drop label={words.filter} width={380} className="journal-menu" button={() => <><Icon name="funnel" size={14} />{words.filter}</>}>
          {(close) => (
            <>
              <button aria-current={!only || undefined} onClick={() => { setOnly(null); close() }}><span>{words.all}</span></button>
              {done.length === 0 && <p className="hint">{words.none}</p>}
              {list('tag', words.byTag, close)}{list('symbol', words.bySymbol, close)}{list('weekday', words.byDay, close)}
            </>
          )}
        </Drop>
        <span className="space" />
        {broker && <Drop label={words.own} width={320} side="right" className="journal-menu second" button={() => words.own}>{(close) => <><button onClick={() => { close(); setLimiting(true) }}><span>{words.limits.open}</span></button><OwnTags /></>}</Drop>}
        <Drop label={words.export} width={210} side="right" className="journal-menu second" button={() => <><Icon name="download" size={14} />{words.export}</>}>
          {(close) => (['csv', 'json'] as const).map((f) => <button key={f} disabled={shown.length === 0} onClick={() => { file(f); close() }}><span>{words[f]}</span></button>)}
        </Drop>
      </div>
      <p className={only ? 'sums' : 'sums all'}>
        {only ? <span>{only.by === 'tag' ? words.withTag : only.by === 'symbol' ? words.withSymbol : words.onDay} <b>{nameOf(only)}</b></span> : <span><b>{words.all}</b></span>}
        <span>{words.trades} <b>{own.trades}</b></span>
        <span>{words.profit} <b className={color(own.profit)}>{signed(own.profit, currency)}</b></span>
        <span>{words.won} <b>{share(own.won)}</b></span>
        {rest ? <span>{words.without[only!.by]} <b>{share(rest.won)}</b></span> : (
          <>
            <span>{t.practice.factor} <b>{own.factor === null ? '–' : price(own.factor, 2)}</b></span>
            <span>{t.practice.average} <b>{own.average === null ? '–' : signed(own.average, currency)}</b></span>
            <span>{t.practice.drawdown} <b>{money(own.drawdown, currency)}</b></span>
          </>
        )}
        {own.trades > 0 && own.trades < enough && <span className="few" title={words.fewHint}>{words.few}</span>}
        <label className="check" title={w.inChartHint}><input type="checkbox" checked={planning.trades} onChange={(e) => desk.prefer({ trades: e.target.checked })} />{w.inChart}</label>
      </p>
      <div className="both">
        {broker && failed && !trades ? <p className="hint">{w.failed} <button className="second" onClick={() => journal.again()}>{w.again}</button></p>
          : !trades ? <p className="hint">{t.trade.loading}</p>
            : shown.length === 0 ? <p className="hint">{source === 'replay' && !book ? words.noReplay : w.none}</p> : (
              <ul className="trades">
                {shown.map((x) => (
                  <li key={x.position}>
                    <button aria-pressed={x === trade} onClick={() => setChosen(x === trade ? null : x.position)}>
                      <time>{at(x.openTime ?? x.closeTime)}</time><b>{x.symbol}</b><span className={x.side}>{t.trade[x.side]}</span><span>{lots(x.volume)}</span>
                      <span className={color(x.profit)}>{signed(x.profit, currency)}</span>
                      <span className="tags" title={tags(x).map(tagName).join(', ')}>{x.open && <i>{w.partly}</i>}{tags(x).map((tag) => <i key={tag} className={isOwn(tag) ? 'own' : ''}>{tagName(tag)}</i>)}</span>
                      {broker && entries?.[x.position]?.picture && <Icon name="image" size={15} />}
                    </button>
                  </li>
                ))}
              </ul>
            )}
        {trade && <Details key={`${source} ${trade.position}`} trade={trade} real={broker} desk={desk} currency={currency} tags={tags(trade)} digits={symbols.get(trade.symbol)?.digits ?? 5} />}
      </div>
    </div>
  )
}

/** The user's own tags over all trades. */
function OwnTags() {
  const entries = useCell(journal.entries)
  const [failed, setFailed] = useState(false)
  const account = journal.keeper()
  const counts = new Map<string, number>()
  for (const { own } of Object.values(entries ?? {})) for (const tag of own) counts.set(tag, (counts.get(tag) ?? 0) + 1)
  const change = (tag: string, to: string | null) => {
    if (account && to !== tag) void journal.renameTag(account, tag, to).then(() => setFailed(false), () => setFailed(true))
  }
  return (
    <div className="own-tags">
      {counts.size === 0 && <p>{words.ownNone}</p>}
      {[...counts].sort(([a], [b]) => a.localeCompare(b, locale)).map(([tag, count]) => (
        <p key={tag}>
          <input
            defaultValue={tag} aria-label={words.rename(tag)} maxLength={40} onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
            onBlur={(e) => { const to = ownTag(e.target.value); if (to) change(tag, to); else e.target.value = tag }}
          />
          <small>{w.count(count)}</small>
          <button className="icon" aria-label={words.drop(tag)} title={words.drop(tag)} onClick={() => change(tag, null)}><Icon name="trash-2" size={14} /></button>
        </p>
      ))}
      <p className="hint" role="status">{failed ? w.unsaved : words.ownHint}</p>
    </div>
  )
}

function Details({ trade: x, real, desk, currency, tags, digits }: { trade: Trade; real: boolean; desk: DeskStore; currency: string; tags: readonly string[]; digits: number }) {
  const entries = useCell(journal.entries)
  const [account] = useState(() => (real ? journal.keeper() : null))
  const entry = real ? entries?.[x.position] : undefined
  const [note, setNote] = useState<string | null>(null)
  const [said, setSaid] = useState<string | null>(null)
  const [picture, setPicture] = useState<string | null>(null)
  const [large, setLarge] = useState(false)
  const typed = useRef<string | null>(null)
  const has = entry?.picture === true

  async function keep() {
    const text = typed.current
    if (text === null || !account) return
    typed.current = null
    try {
      await journal.write(account, x.position, text)
      setSaid(w.saved)
    } catch {
      typed.current ??= text
      setSaid(w.unsaved)
    }
  }
  // Also when the user goes on to another trade.
  const last = useRef(keep)
  last.current = keep
  useEffect(() => () => void last.current(), [])
  useEffect(() => {
    if (note === null) return
    const timer = setTimeout(() => void last.current(), 800)
    return () => clearTimeout(timer)
  }, [note])
  const load = () => {
    if (account) api.picture(account, x.position).then(setPicture, () => setSaid(w.noPicture))
  }
  useEffect(() => (has ? load() : setPicture(null)), [has])

  async function show() {
    if (desk.snapshot().scene.charts.find((c) => c.id === desk.snapshot().active)?.symbol !== x.symbol) desk.show({ symbol: x.symbol })
    desk.prefer({ trades: true })
    const id = desk.snapshot().active
    // The chart changes with the next paint.
    for (let i = 0; i < 20; i++) {
      await new Promise((r) => setTimeout(r, 150))
      if (await journal.reveal(x, id)) return
    }
    setSaid(w.tooOld)
  }
  async function shoot() {
    if (!account) return
    try {
      if (!(await journal.takePicture(account, x.position, x.symbol, desk.snapshot().active))) return setSaid(w.noChart(x.symbol))
      load()
      setSaid(null)
    } catch {
      setSaid(w.unsaved)
    }
  }
  const failed = () => setSaid(w.unsaved)
  const write = (part: { own?: string[]; hidden?: string[] }) => account && void journal.writeTags(account, x.position, part).then(() => setSaid(null), failed)
  const own = entry?.own ?? []
  const hidden = entry?.hidden ?? []
  const known = [...new Set(Object.values(entries ?? {}).flatMap((e) => e.own))].filter((tag) => !own.includes(tag))
  const add = (text: string) => {
    const tag = ownTag(text)
    if (!tag || own.length >= mostOwn) return setSaid(words.bad)
    if (!own.includes(tag)) write({ own: [...own, tag] })
  }
  return (
    <aside className="details" aria-label={w.details}>
      <header><h2>{x.symbol}, {t.trade[x.side]} {lots(x.volume)}</h2><b className={color(x.profit)}>{signed(x.profit, currency)}</b></header>
      {account && (
        <>
          {has && picture && <button className="picture" title={w.enlarge} onClick={() => setLarge(true)}><img src={picture} alt={w.picture(x.symbol)} /></button>}
          <p className="under" title={words.autoHint}><span>{has ? words.auto : words.noPicture}</span><button className="link" onClick={() => void shoot()}>{has ? words.again : words.take}</button></p>
          <div className="tags">
            {own.map((tag) => <button key={tag} className="own" title={words.takeOff(tag)} aria-label={words.takeOff(tag)} onClick={() => write({ own: own.filter((o) => o !== tag) })}>{tag}</button>)}
            <Drop label={words.addName} width={260} className="journal-menu add" button={() => <><Icon name="plus" size={12} />{words.add}</>}>
              {(close) => (
                <>
                  <form onSubmit={(e) => { e.preventDefault(); add(new FormData(e.currentTarget).get('tag') as string); close() }}><input name="tag" aria-label={words.addName} placeholder={words.addName} maxLength={40} autoComplete="off" /></form>
                  {known.slice(0, 8).map((tag) => <button key={tag} onClick={() => { add(tag); close() }}><span>{tag}</span></button>)}
                  {tags.some((tag) => !isOwn(tag)) && <><hr /><h2>{words.automatic}</h2></>}
                  {tags.filter((tag) => !isOwn(tag)).map((tag) => <button key={tag} aria-label={words.takeOff(tagName(tag))} title={words.automaticHint} onClick={() => write({ hidden: [...hidden, tag] })}><span>{tagName(tag)}</span><Icon name="x" size={14} /></button>)}
                </>
              )}
            </Drop>
          </div>
          <textarea
            aria-label={w.note} placeholder={w.placeholder} maxLength={10_000} value={note ?? entry?.note ?? ''} onBlur={() => void keep()}
            onChange={(e) => { typed.current = e.target.value; setNote(e.target.value); setSaid(null) }}
          />
        </>
      )}
      {!real && <p className="hint">{w.onlyBroker}</p>}
      {said && <p className="hint" role="status">{said}</p>}
      <p className="under">
        <span>{x.openPrice === null ? '–' : price(x.openPrice, digits)} {w.to} {price(x.closePrice, digits)}{x.costs !== 0 && `, ${w.costs(signed(x.costs, currency))}`}</span>
      </p>
      <p className="under">
        <button className="link" onClick={() => void show()}>{w.show}</button>
        {has && <button className="link" onClick={() => account && void journal.removePicture(account, x.position).catch(failed)}>{w.removePicture}</button>}
      </p>
      {large && picture && <Large picture={picture} symbol={x.symbol} onClose={() => setLarge(false)} />}
    </aside>
  )
}

function Large({ picture, symbol, onClose }: { picture: string; symbol: string; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null)
  useEffect(() => dialog.current?.showModal(), [])
  return (
    <dialog ref={dialog} className="large-picture" aria-label={w.picture(symbol)} onCancel={onClose} onClick={onClose}>
      <img src={picture} alt={w.picture(symbol)} />
      <button className="second" autoFocus>{w.close}</button>
    </dialog>
  )
}
