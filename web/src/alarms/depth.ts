/** Offers to buy and sell, the best price first. */
export interface Depth { bids: Step[]; asks: Step[] }
export interface Step { price: number; volume: number }

/** Offers far from the price are rarely meant to be filled. */
export const usualSteps = 10

/** The share of the volume that wants to buy, in percent. null without any. */
export function bidShare({ bids, asks }: Depth, steps = usualSteps): number | null {
  const sum = (side: Step[]) => side.slice(0, steps).reduce((all, s) => all + s.volume, 0)
  const [buy, sell] = [sum(bids), sum(asks)]
  // With one side empty nothing can be compared: that is a gap in the data more often than a market.
  return buy > 0 && sell > 0 ? (100 * buy) / (buy + sell) : null
}
