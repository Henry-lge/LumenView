# Data sources besides MT5

A source delivers prices or figures, trading always goes only through MT5. Every source says per symbol what it can do. A
tool is only available if the chosen source has its data.

| Part | State |
| --- | --- |
| Abilities, rights, storage for credentials, MT5 adapter | built |
| Sentiment of Capital.com | built and in the app, checked only against imitated answers |
| Trades, order book and candles of Binance | built, not in any tool of the app yet |
| Prices and candles of Capital.com, futures as a proxy | draft |

## Interface (`crates/feeds`)

The code decides: `lib.rs` (trait `Source`, `Abilities`), `need.rs` (what a tool needs), `rights.rs` (rights), `vault.rs`
(storage), `hub.rs` (credentials), `book.rs` (local order book). Streams deliver:

```rust
enum Event {
    Trade { price, size, aggressor },
    Book { bids, asks },   // the best levels, always the whole state
    Gap(Reason),           // something can be missing before it
}
```

- Trades and book carry `time` (clock of the source) and `at` (arrival in UTC), as in the archive. `Source::clock` names
  the distance of the clock to UTC.
- Channels are limited, an overflow becomes a `Gap`. Order book and large calculations run on a thread of their own.
- What a source cannot do is answered with `unsupported`, never with empty data.
- MT5 is an adapter over the existing trait `Core`. Nothing changes in the core. The core records MT5 ticks itself, the
  adapter does not write them to the archive again.
- COT and US10Y stay in `crates/sources` and only appear in the same list. Ticks go into `crates/archive` under the name
  of their source (`capital/…`) if `keep` allows it.
- Prices of different sources never go into the same series. Every result names its source in `basis`.

## Foreign prices and orders

`crates/feeds` only depends on `crates/api`, and nothing that trades depends on `crates/feeds` (a test checks that).
Candles of foreign sources have a type of their own. The order window, templates, setups, lines for SL and TP, the
automatic management, account rules and price alarms only use MT5. In the chart of a foreign source there are no order
lines and no trading by click.

## Rights

Data only leaves a source as `Labeled<T>`. `for_ai` and `for_disk` hand it out only if the terms allow it, otherwise they
name the source as the reason. What is calculated from it (`map`) keeps the label. That also holds for analysis, overlays,
alarms, events and pictures of the chart, as well as for pictures in the journal and logs.

## What the tools need

| Tools | need | otherwise |
| --- | --- | --- |
| Volume profile, delta, footprint, bubbles, absorption | `trades` and `aggressor` | approximation from `quotes`, with the existing `caveats` |
| Sweeps, structure, liquidity levels | `candles` | locked |
| Spread and pace of ticks | `quotes` | locked |
| Heatmap, DOM, imbalance in the book | `depth` | locked |
| Icebergs, stops | `orders` and `trades` | locked, no approximation |
| Sentiment | `sentiment` | locked |

The answer is `ready`, `approximate` (with reasons) or `missing` (with the missing ability).

## Symbols, and futures as a proxy

`capital::market_of` maps an MT5 symbol to the market at Capital.com, but only if that is certain: currency pairs and a
short list for gold, oil and indices. Everything else counts as not mapped. That the user can change the mapping is not
built yet. Two kinds are planned:

- `same`: the same market at another provider, for example EURUSD at Capital.com.
- `proxy`: a future, for example 6E for EURUSD, 6B for GBPUSD, GC for gold, NQ for NAS100.

Levels from a proxy are moved by the distance of the two prices (median of the last prices at the same time). 6J and other
futures quoted the other way round are inverted before. Without a fresh price on both sides there are no levels. When the
contract changes, the measurement begins anew. A transferred level always carries the note `proxy`.

## Credentials

- Entered only in the app. Saved in the key store of the system or, if that cannot be reached, only until the program
  ends. Never in a file of LumenView. Other programs of the same user may be able to read them there.
- After a rejection there is no new attempt until the user enters the credentials again. Otherwise the account could be
  locked.
- The interface learns whether there are credentials, and the shortened email address. MCP only learns state and
  abilities, and for Capital.com the reason why it does not get the figures.
- Passwords, keys and session tokens have no `Debug`. Errors name a code, never an address, headers or an answer.
- Tests and the simulation use a store in memory. `XDG_CONFIG_HOME` does not separate the key store.
- Requests follow the watchlist and the open chart, never positions.

### Capital.com is strictly limited to reading

A key there always permits trading. That is why exactly one place sends requests, and it knows only a closed list instead
of free paths:

`POST session`, `DELETE session`, `GET markets`, `GET clientsentiment`.

There is no `positions`, `workingorders`, `accounts` and no `PUT session`. The only address is
`demo-api-capital.backend-capital.com`, redirects are not followed. Tests prove that everything else fails before there is
a connection. Names of markets may only contain letters, digits, `_`, `.` and `-`.

## Terms (read on 2026-12-29, no legal advice)

| Source | State | Consequence |
| --- | --- | --- |
| Capital.com (EU, version 21.1, September 2026) | The API is not mentioned. 8.26.1: market data only for own trading, not to be passed on. 8.25.8: automated orders only in their platform | Showing it to the user alone seems compatible, other software is not explicitly allowed. Until that is clear `ai: false`, `keep: false` |
| Binance market data (version 1.0, 4 December 2026) | CC BY-NC-SA 4.0, non-commercial only, attribution, no trading for others, name not for advertising | Possible as long as LumenView is free |

## Order

| | Source | Brings | Cost and condition |
| --- | --- | --- | --- |
| 1 | MT5 | everything so far, market depth measured with EURUSD at one broker | none |
| 2 | COT, US10Y, HistData file | exists, only to be connected | none |
| 3 | Capital.com | sentiment, later prices for the approximations | own key, demo |
| 4 | Binance | real order book and trades with aggressor, only crypto, no single orders | no key, non-commercial |
