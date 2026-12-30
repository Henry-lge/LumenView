/** A share of a whole, kept between 0 and 1. */
export const part = (value: number, whole: number): number => (whole > 0 ? Math.min(1, Math.max(0, value / whole)) : 0)
