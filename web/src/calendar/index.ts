import { live } from '../live'
import { CalendarStore, programCalendar } from './store'

/** The one calendar of this page. */
export const calendar = new CalendarStore({ ...programCalendar, offset: () => live.state.value?.clockOffset ?? null })
export { CalendarPanel } from './Panel'
export { SourceQuestion } from './Source'
export { NewsWarning } from './Warning'
