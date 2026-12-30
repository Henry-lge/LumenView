import type { State, SymbolInfo } from './api'
import { type DeskStore, type Page, pages, useDesk } from './desk'
import { money } from './format'
import { Icon } from './icons'
import type { AnalysisStore } from './analysis'
import { Journal } from './journal/Journal'
import { useCell } from './live'
import { ClosedTrades } from './practice/Closed'
import { venue } from './practice/venue'
import { Editor, type PineStore, Tester } from './pine'
import { t } from './strings'
import { Latest, Portfolio, useSum } from './trading/Portfolio'

interface Props {
  desk: DeskStore
  pine: PineStore
  analysis: AnalysisStore
  chart: string
  symbols: Map<string, SymbolInfo>
  state: State
  onSelect: (symbol: string) => void
}

/** The tabs below the charts. Closed, only their names and the sums stay. */
export function Bottom({ desk, pine, analysis, chart, symbols, state, onSelect }: Props) {
  const { panels } = useDesk(desk)
  const account = useCell(venue.portfolio)
  const positions = account ? account.positions.length + account.checking.length : 0
  const orders = account?.orders.length ?? 0
  const open = panels.open ?? positions + orders > 0
  const mode = useCell(venue.mode)
  const names: Record<Page, string> = {
    closed: t.practice.closed(venue.book()?.saved().closed.length ?? 0),
    journal: t.journal.title,
    positions: t.trade.positions(positions), orders: t.trade.orders(orders), tester: t.pine.tester, editor: t.pine.editor,
  }
  // Only the accounts of this window keep their own list.
  const own = pages.filter((p) => p !== 'closed' || mode !== 'broker')
  const page = own.includes(panels.page) ? panels.page : 'positions'
  return (
    <section className={`bottom ${!open ? 'closed' : page === 'closed' ? 'closed-trades' : page}`} aria-label={t.trade.portfolio}>
      <header>
        <div role="tablist">
          {own.map((p) => (
            <button key={p} role="tab" id={`tab-${p}`} aria-controls="bottom-page" aria-selected={open && p === page} onClick={() => desk.arrange({ page: p, open: true })}>{names[p]}</button>
          ))}
        </div>
        <Latest symbols={symbols} />
        <Totals />
        <button
          className="square" aria-expanded={open} aria-label={open ? t.trade.closeArea : t.trade.openArea} title={open ? t.trade.closeArea : t.trade.openArea}
          onClick={() => desk.arrange({ open: !open })}
        >
          <Icon name={open ? 'chevron-down' : 'chevron-up'} />
        </button>
      </header>
      {/* The editor stays with what was typed, also while nobody sees it. */}
      <div className="page" id="bottom-page" role="tabpanel" aria-labelledby={`tab-${page}`} hidden={!open}>
        {open && (page === 'positions' || page === 'orders') && <Portfolio page={page} symbols={symbols} state={state} onSelect={onSelect} />}
        {open && page === 'journal' && <Journal desk={desk} analysis={analysis} symbols={symbols} />}
        {open && page === 'closed' && <ClosedTrades symbols={symbols} onSelect={onSelect} />}
        {open && page === 'tester' && <Tester store={pine} chart={chart} />}
        <Editor store={pine} chart={chart} hidden={page !== 'editor'} onTester={() => desk.arrange({ page: 'tester', open: true })} />
      </div>
    </section>
  )
}

function Totals() {
  const account = useCell(venue.portfolio)
  const sum = useSum(account)
  if (!account) return <span className="totals">{t.trade.loading}</span>
  return (
    <span className="totals">
      <span>{t.trade.balance} <b>{money(account.balance, account.currency)}</b></span>
      <span>{t.trade.openProfit} <b className={sum === null || sum === 0 ? '' : sum > 0 ? 'up' : 'down'}>{sum === null ? '–' : money(sum, account.currency)}</b></span>
    </span>
  )
}
