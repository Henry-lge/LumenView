import { useState } from 'react'
import type { State, SymbolInfo } from '../api'
import { NewsWarning } from '../calendar'
import type { OrderKind, Side } from '../core/trade'
import { lots, percent, price, signed } from '../format'
import { Icon } from '../icons'
import { useCell } from '../live'
import { venue } from '../practice/venue'
import { OrderCheck } from '../rules'
import { t } from '../strings'
import { planner } from './ask'
import { waitsElsewhere } from './draft'
import { sizer } from './follow'
import { SendOrder, useOrder } from './SendOrder'
import { NumberField, parse, shown } from './common'
import { RealMoney } from './Money'
import { estimate, opens, ratio } from './rules'

const kinds: OrderKind[] = ['market', 'limit', 'stop', 'stopLimit']

interface Props {
  info: SymbolInfo
  state: State
  /** Keeps how the size is chosen. */
  onSize: (byRisk: boolean, percent: number | null) => void
}

/** One of two views of the planned order. The other one are its lines in the chart. */
export function OrderForm({ info, state, onSize }: Props) {
  const portfolio = useCell(venue.portfolio)
  const quote = useCell(venue.quote(info.name))
  const order = useOrder(info.name, state)
  const { draft, side, values, contract, size, locked, busy, volumeOk, check, refused } = order
  const { kind, text } = draft

  const edit = (part: Parameters<typeof planner.editOrder>[2]) => void (waitsElsewhere(planner, info.name) || planner.editOrder(info.name, info.digits, part))
  const begin = (side: Side, kind: OrderKind) => void (waitsElsewhere(planner, info.name) || planner.startOrder(info.name, info.digits, side, kind))
  const set = (name: keyof typeof text) => (value: string) => edit({ text: { [name]: value } })
  const bad = (value: number | null) => value !== null && !(value > 0)
  const from = side && opens({ side, ...values }, planner.source.quote(info.name))
  const result = (to: number | null) => {
    if (!side || !portfolio || to === null || !(to > 0)) return '–'
    const e = estimate(side, from, to, contract?.unitValue == null || !values.volume ? null : contract.unitValue * values.volume, portfolio.balance)
    return e.money === null ? t.trade.notComputable : `${signed(e.money, portfolio.currency)}${e.percent === null ? '' : ` (${percent(Math.abs(e.percent))})`}`
  }
  const chance = side && ratio(side, from, values.sl, values.tp)

  const choose = (byRisk: boolean) => {
    onSize(byRisk, size.percent)
    // Without a number from the risk the smallest order is the best to begin with.
    if (!byRisk && !values.volume) edit({ text: { volume: shown(contract?.volumeMin ?? 0.01) } })
  }
  /** Lots that follow the risk would undo it. */
  const lower = (volume: number) => {
    if (size.on) onSize(false, size.percent)
    edit({ text: { volume: shown(volume) } })
  }
  const stop = (name: 'sl' | 'tp', label: string) => (
    <NumberField label={label} value={text[name]} onChange={set(name)} invalid={bad(values[name])} placeholder={t.trade.none} onClear={() => edit({ text: { [name]: '' } })} />
  )
  return (
    <form
      className="order" aria-label={t.trade.newOrder}
      // Enter in a field sends nothing: only the button does, or Enter in the chart.
      onSubmit={(e) => e.preventDefault()}
    >
      <RealMoney />
      <fieldset disabled={busy}>
        <section>
          <h2>{t.plan.show}</h2>
          <div className="sides" role="group" aria-label={t.plan.show}>
            {(['sell', 'buy'] as const).map((s: Side) => {
              const at = s === 'sell' ? quote?.bid : quote?.ask
              return (
                <button key={s} type="button" className={s} aria-pressed={side === s} disabled={locked !== null} onClick={() => side !== s && begin(s, kind)}>
                  {t.trade[s]}<b>{at ? price(at, info.digits) : '–'}</b>
                </button>
              )
            })}
          </div>
          <div className="segments" role="group" aria-label={t.trade.kind}>
            {kinds.map((k) => (
              <button key={k} type="button" aria-pressed={k === kind} onClick={() => (side ? begin(side, k) : edit({ kind: k }))}>{t.trade.kinds[k]}</button>
            ))}
          </div>
          {kind !== 'market' && (
            <div className="fields">
              <NumberField label={kind === 'stopLimit' ? t.trade.trigger : t.trade.price} value={text.price} onChange={set('price')} invalid={bad(values.price)} />
              {kind === 'stopLimit' && <NumberField label={t.trade.limitPrice} value={text.limit} onChange={set('limit')} invalid={bad(values.limit)} />}
            </div>
          )}
        </section>
        <section>
          <h2>{t.plan.size}</h2>
          <div className="size">
            <div className="segments" role="group" aria-label={t.plan.size}>
              <button type="button" aria-pressed={size.on} onClick={() => choose(true)}>{t.plan.byRisk}</button>
              <button type="button" aria-pressed={!size.on} onClick={() => choose(false)}>{t.trade.volume}</button>
            </div>
            {size.on ? (
              <PercentField value={size.percent} onChange={(value) => onSize(true, value)} />
            ) : (
              <label className="unit"><input inputMode="decimal" autoComplete="off" aria-label={t.trade.volume} value={text.volume} aria-invalid={contract !== null && (!volumeOk || refused)} onChange={(e) => set('volume')(e.target.value)} /></label>
            )}
          </div>
          {size.on && size.sized && 'lots' in size.sized && <p className="row-of"><span>{t.plan.makes}</span><b>{lots(size.sized.lots)} {t.trade.volume}</b></p>}
          {size.on && size.sized && 'problem' in size.sized && <p className="warn">{t.plan.noSize[size.sized.problem]}</p>}
          {size.on && <p className="hint">{t.plan.follows}</p>}
          {draft.size && <p className="hint">{t.plan.once(draft.size.from, sizer.own.on && sizer.own.percent !== null ? `${shown(sizer.own.percent)} %` : null)}</p>}
          {!size.on && contract?.volumeMin != null && contract.volumeMax != null && !volumeOk && (
            <p className="hint">{t.trade.volumeRange(lots(contract.volumeMin), lots(contract.volumeMax))}</p>
          )}
        </section>
        <section>
          <div className="fields">{stop('sl', t.trade.sl)}{stop('tp', t.trade.tp)}</div>
          {side && <p className="hint with-icon"><Icon name="grip-vertical" size={14} />{t.plan.orDrag}</p>}
        </section>
      </fieldset>
      {side && (
        <>
          <section className="numbers">
            <p className="row-of"><span>{t.trade.possibleLoss}</span><span>{result(values.sl)}</span></p>
            <p className="row-of"><span>{t.trade.possibleProfit}</span><span>{result(values.tp)}</span></p>
            <p className="row-of"><span>{t.plan.chance}</span><b>{chance === null ? '–' : `1 : ${price(chance, 2)}`}</b></p>
          </section>
          {check && <OrderCheck {...check} />}
          <section>
            <NewsWarning symbol={info.name} />
            {values.sl === null && <p className="warn">{t.trade.noStop}</p>}
            <SendOrder order={order} label={`${(values.kind === 'market' ? t.trade.confirm : t.trade.placeOrder)[side]}${volumeOk ? ` · ${lots(values.volume!)} ${t.trade.volume}` : ''}`} onLots={lower} />
            <button type="button" className="quiet" disabled={busy} onClick={() => planner.discardOrder()}>{t.plan.drop}</button>
            <p className="hint">{t.trade.estimate}</p>
          </section>
        </>
      )}
      {!side && locked && <section><p className="warn">{locked}</p></section>}
    </form>
  )
}

/** Keeps what is typed, also while it is not a number yet. */
function PercentField({ value, onChange }: { value: number | null; onChange: (value: number | null) => void }) {
  const [text, setText] = useState(shown(value))
  const read = (s: string) => {
    const n = parse(s)
    return n !== null && n > 0 && n <= 100 ? n : null
  }
  // Somebody else may have changed it meanwhile.
  const now = read(text) === value ? text : shown(value)
  return (
    <label className="unit">
      <input
        inputMode="decimal" autoComplete="off" aria-label={t.plan.riskPercent} value={now} aria-invalid={read(now) === null}
        onChange={(e) => {
          setText(e.target.value)
          onChange(read(e.target.value))
        }}
      />
      <span>%</span>
    </label>
  )
}
