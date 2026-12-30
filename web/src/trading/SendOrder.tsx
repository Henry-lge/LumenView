import type { State } from '../api'
import { useCell } from '../live'
import { tag } from '../practice/tag'
import { Refused, useCheck, w as words } from '../rules'
import { t } from '../strings'
import { planner } from './ask'
import { sizer } from './follow'
import { useLocked } from './gate'
import { onlyFresh } from './keys'
import { usePlan } from './PlanBar'
import { isVolume, problemOf } from './rules'

/** The draft of a symbol and all that may keep it from being sent. */
export function useOrder(symbol: string, state: State) {
  useCell(sizer)
  const size = sizer.sizeFor(symbol)
  const locked = useLocked(state)
  const plan = usePlan()
  const draft = planner.orderFor(symbol)
  const { side } = draft
  const contract = planner.source.contract(symbol)
  const values = planner.orderValues(draft)
  const problem = side && problemOf(planner.checkOrder())
  const check = useCheck(problem ? null : side, symbol)
  return {
    draft, side, contract, values, size, locked, problem, check,
    // What goes out stays as it is until the answer is there.
    busy: plan.order.phase !== 'open',
    volumeOk: contract !== null && isVolume(contract, values.volume),
    refused: check?.verdict.refused ?? false,
  }
}

interface Props {
  order: ReturnType<typeof useOrder>
  label: string
  /** For the lots that the rules still allow. */
  onLots: (volume: number) => void
}

/** The only button that sends a draft out of a form, and why it cannot. */
export function SendOrder({ order: { draft, side, size, locked, problem, check, busy, refused }, label, onLots }: Props) {
  if (!side) return null
  // Lots that follow the risk need no complaint of their own about them.
  const why = problem && !(size.on && problem === 'volume') ? (problem !== 'wrongSide' ? t.plan.problems[problem]
    : planner.checkOrder().price === problem ? t.trade.wrongPrice(`${t.trade[side]} ${t.trade.kinds[draft.kind]}`, (side === 'buy') === (draft.kind === 'limit')) : t.trade.wrongSide) : null
  return (
    <>
      {why && <p className="error">{why}</p>}
      {draft.note && <p className="error" role="alert">{draft.note}</p>}
      {locked && <p className="warn">{locked}</p>}
      {refused && !busy ? <Refused {...check!} onLots={onLots} /> : <button type="button" className={`primary ${side}`} disabled={busy || locked !== null || problem !== null} onKeyDown={onlyFresh} onClick={() => void planner.sendOrder()}>
        {busy ? t.trade.sending : tag(label)}
      </button>}
      {check && !refused && check.verdict.problems.length > 0 && <p className="warn">{words.onlyTold}</p>}
    </>
  )
}
