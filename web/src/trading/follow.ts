import { now } from '../live'
import { venue } from '../practice/venue'
import { equityOf } from './account'
import { lines, planner } from './ask'
import { Sizer } from './sizing'

/** The size of the draft of this page. */
export const sizer = new Sizer(planner, () => equityOf(venue.portfolio.value))

// The lines tell the profit. Once per second is enough for that.
now.subscribe(() => venue.portfolio.value?.positions.length && lines.draw())
