# Interface of the Rust core, version 1.1

For everything that builds on the core: the local server, the guard (`crates/guard`), the MCP server
(`crates/mcp`), Pine Script in the browser. The types and the trait `Core` in `crates/api` are binding.
This document gives the rules behind them. The existing interface still follows
[`interface.md`](interface.md), with field names of its own and seconds.

## Rules

- JSON fields and enums in camelCase, timeframes `M1 M5 M15 M30 H1 H4 D1 W1 MN1`.
- Times are Unix milliseconds. `time` and `openTime` are server time, just as delivered: the clock of
  the broker, as if it were UTC. The distance to UTC is in `AccountInfo.serverUtcOffsetMinutes`.
  Only `Quote.receivedAt` is real UTC.
- Prices and lots are numbers. The core rounds prices to `digits` and lots down to `volumeStep`.
  Lots below `volumeMin` give `invalidArgument`, they are never rounded up.
- Tickets and `magic` are strings.
- Unknown is `null`, never 0. There is a quote only once bid and ask are known, before that `noQuote`.
- The password and the account number are never in answers, events or errors. Accounts are called `accountId`.
- `accountId` stays the same over a restart and another login. It is an HMAC-SHA256 of server name and
  account number, cut to 128 bits. Its key is in `account-key` in the data folder of the app, readable only
  for the user. If the file is damaged, the app does not start, instead of silently making a new key.

## Reading

- `candles`: ascending, `to` is exclusive, at most 5000. Fewer than `count` is allowed. Empty means that there is
  nothing older. What the broker no longer has comes from the [archive](archive.md), if it is there.
- `ticks`: only what this program recorded itself, the latest `most` in the period. Empty means that nothing was
  recorded, not that nothing moved. A tick with `gap` does not follow the one before it. See [archive.md](archive.md).
- `closed` is true once the period is over on the server's clock or a newer candle is there.
  While the offset of the server's clock is unknown, the smallest possible one counts (14 hours behind UTC).
  The server can still correct the last closed candle, which then comes again.
- `deals`: `from` is inclusive, `to` is exclusive. Deposits and withdrawals are not included.
  When two positions close each other ("close by"), those are two `out` deals with the same `order`
  and different `position`. The result is only on one of them, the other has `profit` 0.
- `positions` and `pending_orders` return only what the broker confirmed and what fits its history. If that is not
  certain, the error is `unconfirmed`, never an old or incomplete list. If only the connection is missing, it is
  `notConnected`. An order that was just filled is in the list only once the broker has reported the position.
- `Position.profit` is calculated by the core with the current quote, `null` without a quote or a conversion.
- `sl` and `tp`: `null` means not set, for pending orders also "not known".
- `equity` is calculated by the core from the open positions, the server does not send it. It and `freeMargin` are
  `null` while the state of the positions is not certain. `margin` and
  `freeMargin` are `null` while positions or orders are open.
- `positionsChanged`, `ordersChanged` and `account` come after every change on the account, also by
  other programs.
- `watch` and `watch_candles` return a `Watch`. The subscription ends when it is dropped. Several users
  do not disturb each other, the core subscribes to what all want together. There are `Candle` events only for charts
  that somebody follows with `watch_candles`.
- `watch_depth`, `depth` and `depth_history`: order books of the broker, at most 4 symbols for each call, and readable
  only while somebody watches them. There are no events for them here. Rules and fields are described in
  [Market depth](interface.md#market-depth).
- `events`: after `Lagged`, events are missing, so read the state again.

## Orders

- Orders are sent on every account with hedging on which the server allows trading, so also with real money.
  Otherwise, and as long as the server has not reported the account yet, the error is `tradingDisabled`.
- `isDemo` comes from the server's answer: `null` for contests and unknown values. Treat that like
  real money.
- If the symbol lacks something that an order needs (lot limits, price step, execution mode), the order is
  refused with `invalidArgument`.
- `Err` from these four functions always means that nothing was sent, for certain. For
  connection problems before sending, the code is `notSent`, for an uncertain state of the positions `unconfirmed`;
  `timeout` and `protocol` do not occur.
- As soon as bytes could be on their way, there is an `OrderResult`: `rejected` with `retcode`, or `unknown`.
  `rejected` exists only for codes that certainly rule out an execution. Processing errors (10011),
  timeouts (10012), a missing connection to the trade server (10031) and foreign codes are `unknown`.
- `place_order`, `modify`, `cancel` and `close` need a certain state of the positions, otherwise `unconfirmed`. For
  changes this also holds if the position or order changed shortly before sending: `keep` would otherwise write an
  old stop loss back.
- While an earlier order is unclear, `place_order` refuses every new one with `unclearOrder`, from the user
  and from the AI. Unclear means that the result is `unknown`, or that the reported position has been missing from the
  list for more than 10 seconds. The lock ends when the core finds the order or the user reports it as checked with
  `dismiss`. The AI cannot do that. The lock also holds after a restart: the core then goes on waiting for positions
  that were not listed yet, too. `modify`, `cancel` and `close` still work.
- If the user has set rules for the account, `place_order` asks them before every new order (`App::set_gate`), no matter
  who sends it. `ruleBroken` means that the order would break a rule or that the account is locked. `rulesUnknown`
  means that this could not be said for certain within a second. In both cases nothing was sent, and the id
  stays free. A `clientOrderId` that is already known returns its result during a lock as well. `modify`, `cancel`
  and `close` always work.
- Only one new order is on its way at any time. The next one waits for its answer and is checked only then.
  If that takes longer than 3 seconds, the error is `notSent`, and it is not sent any more.
  The same holds if it then waits for a `modify`, `cancel` or `close` without an answer. For the same
  `clientOrderId` once more there is no such limit: `notSent` would be wrong while the first one can still go out.
- A market order goes out with the price at the moment of sending. If that is older than a minute, the error is `noQuote`.
- `unknown` means perhaps executed. Never send again, first compare with positions, orders and deals.
- The same `clientOrderId` never sends twice but returns the known result.
  This also holds after a restart: every new order is in `orders.jsonl` before it is sent. The same id with
  other content is `invalidArgument`. If certainly nothing was sent, the id is free again.
- The comment of every new order begins with a mark of 12 characters, `TU…` for the user and `TA…` for
  the AI. With it the core finds unclear orders again. The result comes as the event `order`. Without this
  mark nothing is matched, even if symbol and lots fit.
- After an unclear `modify`, `cancel` or `close` the ticket is locked (`notSent`) until the comparison
  is done. Its results also come as the event `order`, with `ticket`.
  If a pending order was filled before an unclear `cancel` arrived, the result is `filled`.
- `status`: `filled` executed, `partial` only partly and the rest expired, `placed` for pending orders
  and for changes that the server accepted.
- Stop loss and take profit both go to the server with every `modify`. If it does not say whether one is set,
  or contradicts what it confirmed itself, `keep` is `invalidArgument` for this value, and
  nothing is sent. The user then has to set or remove the value explicitly. What the server
  confirmed in this session counts as known until a change ends unclear.
- `modify` with `onlyTighter: true` sets the stop loss of a position only if it certainly becomes tighter: higher for a
  buy, lower for a sell, compared after rounding to the price step. If none is set, any new one is allowed.
  The core checks this against the state of the positions and once more right before sending, even if the change had to
  wait for another one. Otherwise nothing is sent:
  - `notTighter`: the present stop loss is the same or tighter.
  - `unconfirmed`: the server does not tell the stop loss or take profit, or the position has just changed, for
    example on a phone. Then decide again with the new state. The core cannot know a change that the server had not
    reported yet at the moment of sending.
  - `invalidArgument`: `sl` is not `set`, or the ticket is a pending order.

  Without the field it is `false`, and none of this is checked. It is not offered to the AI.
- `OrderResult.clientOrderId` is `null` for `modify`, `cancel` and `close`.
- Unknown fields in `OrderRequest` and `Modify` are an error. A typing error in `sl` must not lead to an
  unprotected order.
- `Change` in JSON: `"keep"`, `"clear"` or `{"set": 1.05}`. Without the field it is `keep`.

## AI

- `crates/guard` puts itself around the real core as a `Core` and checks everything from `Actor::Ai`. By default
  it is locked. The AI never reaches the unguarded core.
- A permission for the AI ends at logout and when the app quits, even if the `accountId`
  stays the same.
- Orders of the AI carry the mark `TA…` in the comment. As far as is known today, a magic number cannot be set
  over this protocol.
- The AI may change and close only tickets that the core itself has stored as the AI's, otherwise
  `notOwned`. The mark alone is not enough.

## Analysis

`crates/analysis` calculates from the candles and quotes of any `Core`, so also on top of the guard:
`Analyst::new(core)`, then `analysis(...)` or `overlays(...)`. It never sends orders.
`changes()` reports every new answer over a broadcast channel (`Change` with `revision` and `notable`). It calculates
only on request: whoever wants to hear of changes asks every few seconds, as long as somebody listens.
Everything shown is in `Analysis` and `Overlays`, the interface only makes words and drawings of it.

- Swings, BOS, CHoCH, order blocks and FVGs come only from closed candles. Swings and breaks
  never disappear in hindsight, zones end only with a close beyond them or when they are filled. `testing` for a level
  means not decided yet. A level is `broken` once three candles in a row close beyond it, also after a sweep (then
  `broken` is later than `reached`). `active` for a setup depends on the price of the moment.
- Unknown is `null`. `delta` is always `null`, the server does not name a side of the ticks.
- Volume is tick volume, compared with the same time of day of the last 20 days, not with the same weekday.
- Sessions follow the clock in London and New York. Asian range: 0:00 UTC until London opens.
- `RiskSettings` are the user's rules for what is shown. The limits for orders of the AI are only in the
  guard.
- Candles are cached for each symbol, at most five timeframes. What nobody needed for 5 minutes
  is dropped at the next question.

## Browser

`web/src/core/feed.ts` provides `CandleFeed` with `symbolInfo`, `candles` and `subscribe`. Pine
calculates in a web worker without network and without orders, the page passes the candles in.

## Schemas

With the feature `schema`, all types derive `schemars::JsonSchema` (schemars 1), for the
tool descriptions in `rmcp`.
