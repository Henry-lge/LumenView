# External sources

`crates/sources` gets figures that no broker sends. Built in are only public sources without a key and without an account
that allow this use.

| Source | Content | As of | Published |
|---|---|---|---|
| CFTC, Commitments of Traders (legacy, futures only) | Net positions of speculators, hedgers and small traders | weekly, mostly Tuesday | mostly Friday, later after holidays |
| US Treasury, Daily Treasury Par Yield Curve | Yield of the US government bond with a term of 10 years | every trading day | the same evening |

## Rules

- A request reveals nothing about the user. It is always the same, no matter which charts or positions are open. That is
  why the COT report always asks for all markets.
- There is at most one request an hour, and only if somebody looks at the figures. After a failure there is a pause of ten
  minutes.
- Values never leave without their source: origin, date, time of publication and the last error. If the source fails, the
  old values stay, with the reason.
- If a value is missing, it is missing. It never becomes a zero.

## Time of publication

In hindsight (replay, backtest, chart) a figure only counts from its publication on. `published.certain` says whether the
source itself names the time.

- **COT:** The CFTC names the time at which a row appeared. Rows before 2022-09-13 were loaded later. For them the date
  plus 7 days is a careful assumption.
- **US10Y:** The time only counts if it is on the same day. The Treasury builds older entries anew. For them the date plus
  1 day applies.

If a figure is corrected later, the first certain time stays.

## Not built in

- **Sentiment of private traders:** only with your own key at a provider.
- **VIX, DXY and US10Y live:** come as CFDs from the broker if it offers them. For bonds that is a price and not a yield.
