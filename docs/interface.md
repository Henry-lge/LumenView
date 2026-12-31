# Interface between the user interface and the core

The reference is `crates/app/src/server.rs` (core) and `web/src/api.ts`, `live.ts`, `feed.ts` (user interface).

## Access

- The core listens only on `127.0.0.1:<port>` and serves `web/dist` at `/`.
- It prints the start link `http://127.0.0.1:<port>/#start=<code>`. The code works once.
- `POST /api/session` with `{"code": "…"}` exchanges it for the cookie `lumenview_<port>`
  (`HttpOnly`, `SameSite=Strict`, `Path=/`, without expiry). Answer 204, otherwise 401.
- Every request: the header `Host` has to be exactly `127.0.0.1:<port>`, otherwise 403.
- Every request under `/api/`, also the WebSocket: `Origin` has to be exactly `http://127.0.0.1:<port>`,
  otherwise 403. Except for `session` the cookie is required, otherwise 401 with `{"code":"session"}`.
- The headers of every answer (CSP, `nosniff`, `no-store` and more) are in `server.rs`. WebAssembly is allowed: `script-src 'self' 'wasm-unsafe-eval'`, `worker-src 'self' blob:`.

## Calls

All are `POST /api/<name>` with `Content-Type: application/json` (otherwise 415) and a JSON object of up to
64 KiB, `{}` without input. Broken JSON gives 400. Success is 200 with JSON, `null` without a result.
The field names of the input are spelled as in this table.

| Name | Input | Result |
| --- | --- | --- |
| `state` | | `{state: State, settings: Settings, env: Env}` |
| `connection` | `symbol` | `{answerMs, answers: [{at, ms}], ticksPerSecond}`: how long the server takes to answer, now and every ten seconds of the last hour. `null` means unknown |
| `search` | `query` (2 to 100 characters) | `[{company, servers: [string]}]` |
| `login` | `server`, `login` (number), `password`, `remember` (to remember server and number) | `null` once connected |
| `trust` | `server`, `sha256` | `null`; only for the certificate that `login` reported last |
| `logout` | `atOnce` (optional) | `null`, also forgets the credentials from `.env`. Waits briefly for orders and changes on their way, also for those of the AI and the automation. If that takes too long: error `busy`, the login stays. `atOnce` does not wait |
| `login/known` | `id` from `accounts`, `password` | like `login`, for a remembered account |
| `accounts` | | remembered accounts: `id`, `server`, `ending` (last digits). The whole number never leaves the program |
| `accounts/forget` | `id` | `null` |
| `login/env` | | `null`; repeats the login over `.env` after `trust` |
| `reconnect` | | `null`; disconnects and connects again |
| `symbols` | | `[{name, description, path, digits}]`, sorted by name |
| `watchlist` | | `[string]` |
| `watchlist/set` | `symbols` (the list shown, at most 200, without duplicates), `lists` (optional, all lists as any JSON) | `null` |
| `watchlist/lists` | | all lists of the server as stored last, or `null` |
| `watch` | `symbols` (at most 50) | `null`; quotes come for these symbols, also without a watchlist. Replaces the list before, ends at logout |
| `depth/read` | `symbol` | the `Depth` of now, see [Market depth](#market-depth). `notFound` if nobody watches the symbol |
| `depth/history` | `symbol`, `from` (Unix milliseconds, UTC) | `symbol`, `moments: [DepthMoment]`, ascending, beginning with the one that held at `from`. Errors as for `depth/read` |
| `history` | `symbol`, `timeframe`, `before`, `count` (at most 5000) | `[Bar]` |
| `plugins` | | `{ sandbox, folder, plugins }`: whether Python plugins can run isolated here, where their files are and which there are |
| `plugins/read` | `id` | the source text that the user sees before allowing it |
| `plugins/add` | `source` | the plugin; it is off, even if one with the same id was on |
| `plugins/on` | `id`, `hash`, `rights` (`candles`, `trades`) | the plugin; holds only for exactly this text |
| `plugins/off`, `plugins/remove` | `id` | `null` |
| `market` | | `{ failed, entries }`: what the marketplace offers. `failed`: the list could not be reached, `entries` is then the last one |
| `market/read` | `id`, `version` | the source text, only if it fits the checksum of the list, otherwise `{ code: "checksum" }`. Installs nothing |
| `plugins/run` | `id`, `work`: `{ symbol, timeframe, digits, bars, inputs, trades }` | `{ kind: "drawn", drawn, notes }` or `{ kind: "failed", message, line, notes }` |
| `analysis` | `symbol`, `timeframe`, `revision` | `Analysis`, or `null` if it still has `revision` |
| `analysis/overlays` | `symbol`, `timeframe`, `revision` | `Overlays`, or `null` as above |
| `analysis/events` | `symbol`, `days` (at most 30) | `{ from, clock, events }`: what happened in this time, the latest first. Complete from `from` on. High spread and active setups only since the program has been watching the symbol |
| `analysis/spreads` | `symbol` | `{ unit, usual, parts }`: the largest spread for every four minutes of the last four hours, the oldest first, with its ratio to the usual one (mean of the last half hour). Only since the program has been watching the symbol |
| `archive/state` | | `Records`: limits, size, problem, clock of the broker and, for each symbol, what is recorded, see [archive.md](archive.md) |
| `archive/days` | `symbol`, `from`, `to` (milliseconds, server's clock) | ticks for each day: `[{day, count, first, last, gaps, damaged}]`, without empty days |
| `archive/ticks` | `symbol`, `from`, `to` | `Recording`: the latest 50,000 ticks in the period, `more` means that there are older ones in it |
| `archive/imported` | `symbol`, `from`, `to` | `{placed, certain, spans}`: times without a gap in imported files, converted to the server's clock. `placed: false`: there are some, but this clock is not known yet. `certain: false`: for that time it is calculated from daylight saving time |
| `archive/importedTicks` | `symbol`, `from`, `to` | like `archive/ticks`, but from imported files, with `placed` |
| `archive/gaps` | `symbol`, `timeframe`, `from`, `to` | gaps in the candles: `[{from, to, kind}]` |
| `archive/refill` | `symbol`, `timeframe`, `from` | `{left}`: fetches missing candles since `from`, at most 10 requests for each call. Repeat until `left` is 0 |
| `archive/record` | `symbol`, `on` (`null`: no choice of its own any more) | `null` |
| `archive/limits` | `on`, `megabytes`, `tickDays`, `candleDays` (`null`: without end) | `null`; immediately deletes what is above them |
| `archive/delete` | `source`, `symbol` | `null`; deletes ticks and candles for good |
| `archive/checks` | | `{on, last, running, failed}`: loading missing candles of the last 30 days, at the start, after every interruption and every six hours |
| `archive/check` | | as above; starts it now |
| `archive/turn` | `on` | `null` |
| `archive/open` | | `null`; opens the folder on this computer |
| `import/begin` | `zone` (`est`: five hours behind UTC without daylight saving time, `utc`) | number for the next calls. Errors as `{code}`: `tooMany`, `gone`, `noRoom`, `storage` |
| `import/piece` | `id`, `text` (at most 3 MB) | `null`; piece by piece, also in the middle of a line |
| `import/check` | `id`, `symbol` | `{ticks, first, last, broken, brokenLines, gaps, moreGaps, already}`; times in UTC, stores nothing yet |
| `import/store` | `id`, `symbol` | as above without `already`; replaces what is already imported from this time |
| `import/drop` | `id` | `null` |
| `sources/state` | | for each source `{id, on, origin, page, read, failure, asOf, published}`, see [external-sources.md](external-sources.md) |
| `sources/turn` | `id` (`cot`, `treasury`), `on` | `null` |
| `sources/cot` | `symbol`, `from`, `to` (publication, UTC) | `{source, markets: [{id, name, reports}]}`; without a fitting future `markets` is empty |
| `sources/yields` | `from`, `to` | `{source, values}`: US10Y as a daily value in percent |
| `sources/gauges` | | `{us10y, vix, dxy}`: symbols of this broker that the user chose, or `null` |
| `sources/choose` | `us10y`, `vix`, `dxy` | `null` |
| `calendar/read` | | `{on, ask, read, failed, releases}`: the economic calendar, off until a source is chosen; asks at most once an hour. `ask`: it already ran before it was a choice, and the answer is still missing |
| `calendar/choose` | `source`: `forexFactory`, or `null` for off | `null` |
| `feeds/state` | | `{waiting, mt5, capital}`: what the broker and Capital.com can do and how the access stands; `waiting` while the key store is still opening |
| `feeds/ai` | | the same without the account, for the AI access; `withheld`: only the user sees the numbers |
| `feeds/capital/test` | `access` (`login`, `key`, `password`; without `access` the present one), `symbols` | `{price, reading}`; stores nothing |
| `feeds/capital/connect` | `login`, `key`, `password` | `system` or `untilExit`: where the access is kept |
| `feeds/capital/turn` | `on` | `null`; whether the sentiment is fetched |
| `feeds/capital/remove` | | `null` |
| `feeds/sentiment` | `symbols` (at most 200) | `{at, shares, missing, unknown}`; asks for each market at most every four minutes |
| `screener/start` | `symbols`, `timeframe` (M5 to D1) | `null`; begins a scan and ends the one before |
| `screener/stop` | | `null`; keeps what was found |
| `screener/read` | `id`, `from` | `Scan` with the finds from number `from` on, if `id` is still the current scan, otherwise with all |
| `analysis/study` | one of the tools from [analysis-tools.md](analysis-tools.md), up to 1 MiB | `{tool, result}`, `result` is `null` if the data is not enough |
| `settings/analysis` | `value` (any JSON up to 64 KiB, `null` deletes) | `null` |
| `settings/pine` | `value` (any JSON up to 1 MiB, `null` deletes) | `null` |
| `settings/layouts` | `value` (any JSON up to 4 MiB, `null` deletes) | `null` |
| `settings/confirmation` | `accountId`, `without` (`true`: send moved lines on this account without confirmation) | `null` |
| `trade/contract` | `symbol` | `Contract` |
| `trade/place` | `accountId`, `order` (`OrderRequest`) | `OrderResult` |
| `trade/modify` | `accountId`, `ticket`, `change` (`Modify`) | `OrderResult` |
| `trade/cancel` | `accountId`, `ticket` | `OrderResult` |
| `trade/close` | `accountId`, `ticket`, `volume` (`null` = all) | `OrderResult` |
| `trade/dismiss` | `accountId`, `clientOrderId` | `null`; the user has checked the unclear order or the missing position, new orders work again |
| `account/deals` | `accountId`, `from`, `to` (Unix milliseconds, server's clock) | list of `Deal`, see `core-api.md` |
| `journal` | `accountId` | notes for each position: `{ "<position>": { note, picture, tags, own, hidden } }` |
| `journal/note` | `accountId`, `position`, `note` | `null`; replaces the note, an empty one removes it |
| `journal/tags` | `accountId`, `position`, and any of `tags`, `own`, `hidden` | `null`; replaces the lists named: marks from the entry, own tags, removed marks. At most 40 each, at most 40 characters each |
| `journal/picture` | `accountId`, `position` | the picture as a data URL |
| `journal/picture/set` | `accountId`, `position`, `picture` (JPEG as a data URL, or `null`) | `null`; replaces or removes the picture |
| `notify/say` | `text`, `language` (`de` or `en`), `speaker` (`system`, `female`, `male`), `rate` and `volume` from 0 to 100, `again`: even if it was said just now | `true` once the text has been read aloud with `spd-say`, `false` if the computer has no voice |
| `trade/plan/set` | `accountId`, `ticket`, `rules` (`Rules` in `crates/manager`, distances as a price difference) | `null`; replaces the automation of a position or waiting order |
| `trade/plan/remove` | `accountId`, `ticket` | `null`; ends it |
| `trade/plan/resume` | `accountId`, `ticket` | `null`; the user has checked, it goes on |
| `rules` | | all accounts with rules: `accountId`, `profile`, `locked` (`daily`, `max` or `null`), `lockedUntil`, `status` (from the last time it was logged in, without days) |
| `rules/read` | `accountId` | `{profile, status, log, unreadable}`; `status` with all days, `null` while the account is still being read or is not logged in |
| `rules/set` | `accountId`, `profile` (whole) | `null`; replaces the account rules. Looser rules do not lift a lock |
| `rules/remove` | `accountId` | `null`; `ruleBroken` while the account is locked |
| `rules/lift` | `accountId` | `null`; ends a daily lock if the rules allow it (`unlock: "confirmed"`), otherwise `ruleBroken` |
| `rules/restart` | `accountId`, `startBalance` | `null`; a new phase from now on, lifts every lock |
| `rules/correct` | `accountId`, `base`, `peak` (amounts or `null`) | `null`; starting value of the day and highest value, as the prop firm shows them |
| `rules/check` | `accountId`, `order` (`OrderRequest`) | `Verdict`, without sending anything; `null` without rules, `rulesUnknown` if the state is not certain right now |
| `ai/state` | | `{url, token, accountId, currency, isDemo, marginMode, status, log}`, see `ai.rs`; without an account `accountId`, `currency` and `status` are `null` |
| `ai/policy` | `accountId`, `policy` (whole) | `null`; permission and limits of the AI, `null` means no limit |
| `ai/stop` | | `null`; emergency stop for every AI, also after a restart. Ends the permission of all accounts and then cancels the waiting orders of the AI in the background, as long as `status.cancelling` holds |
| `ai/resume` | | `null`; lifts the emergency stop. The permission stays off for all accounts, symbols and limits stay. The cancelling goes on |
| `ai/cancel` | `accountId` | `null`; ends the permission and cancels the waiting orders of the AI like `ai/stop`. Until then `ai/policy` gives no permission (`limitExceeded`) |
| `ai/acknowledge` | `accountId` | `null`; the user has checked unclear orders of the AI |

The `ai` calls give 404 when the AI access is off. `ai/stop` locks even when it answers with 422: then
it only could not be stored.

`settings/pine` and `settings/layouts` store `value` unchecked, it is then in `Settings.pine` and
`Settings.layouts`. For these calls a correspondingly larger request is allowed, above that the answer is 413.
`Settings` comes only as an answer to `state`, never as an event.

`Settings.confirmFreeAccounts` names the accounts on which the interface sends moved lines without asking. It is
missing as long as it is to ask everywhere. Paper account and replay are there together as `practice:`. The earlier
`withoutConfirmation` counted for all accounts and is not taken over.

The types of the `trade` calls and their rules are in [core-api.md](core-api.md) and
`web/src/core/trade.ts`. An error (422) there always means that nothing was sent, for certain. If the
program does not answer at all, the result is unclear.

`Analysis` and `Overlays` are in `crates/analysis/src/types.rs` and `web/src/analysis/types.ts`, times are
milliseconds there (server's clock). Errors carry the codes of the `trade` calls. The interface asks only for
visible charts and with an open analysis page or watchlist (there for the events), without questions the program
calculates nothing. The user's risk rules are at `settings.analysis.risk`: `percent`, `daily` and `max`
(`{value, percent}`), `startBalance` and `spreadLimit` (percent of the ATR, otherwise 30). They change only the
analysis, also the one that an AI reads. They do not lock orders.

Beside them are `settings.analysis.setup` (how setups are judged, `SetupRules` in `crates/analysis/src/setup.rs`)
and `settings.analysis.reading` (from when on something counts as a swing, zone, level, spike, absorption or divergence, `Reading` in
`crates/analysis/src/reading.rs`). What is missing has the usual value. If one value is invalid, the whole set counts
as not set. `reading` applies to the analysis, overlays, events, all tools of `analysis/study` and the next run of the
screener.

`settings.analysis.hours` (`Hours` in `crates/analysis/src/hours.rs`) says when the sessions begin and end, in minutes of
the day: `asia` in UTC (`to: null`: until London opens), `london` and `newYork` by the clock there. If `to` is not after
`from`, the session ends on the next day. It applies in the same places and in the journal, and is taken whole or not at
all as well. `settings.analysis.lead` (`Lead` in `crates/analysis/src/lead.rs`) says which of M15, H1, H4 and D1 decide
on the bias: `m15`, `h1`, `h4`, `d1`, at least one of them. The momentum is that of the shortest one.

`settings.analysis.tags` (`TagLimits` in `web/src/journal/limits.ts`) says from when on a trade in the journal gets its
automatic tags: `scalp`, `reentry` and `news` in minutes, `spread` in times the usual one, `trend` and `market` as
timeframes. Only the window reads it, whole or not at all. `scalp` and `reentry` apply to all trades, the rest is noted
when a position opens.

Some things are fixed on purpose. The average true range is over 14 candles everywhere, as it is the unit of the other
values. The matrix shows M15, H1, H4 and D1, and there are three kinds of setups. The strength of an event counts the
same points for everybody, the setups of the past have the same deadlines, and the momentum is the MACD 12, 26, 9. The
columns of `dataset` never follow the settings of the averages, the RSI and the OTE zone: a column has to mean the same
in every file. Whoever wants other rules writes them in Pine or as a plugin.

The user sets account rules (`rules/…`) separately for each account, nothing is preset. `Profile`, `Status`,
`Verdict` and the events in the log are in `crates/prop`, all times are Unix milliseconds in UTC. A
rule with `null` is not checked. Percentages always refer to `startBalance`. With `lock: true` the program checks
every new order, also those of the AI (`ruleBroken`, `rulesUnknown`). `requireStop: true` lets only orders with a
stop loss out. The field is missing while it is off. Without it an order without a stop loss passes a loss limit as
long as something is left after what the open positions and orders can lose: its own loss is not known, and the
interface says so. Changing, cancelling and closing always work, and
it never closes anything itself. So a stop loss can be moved further away or removed afterwards, and nobody
checks that. `approximate: true` means that a part of the past is not known for certain, for
example because the program was not running. An AI can only read the rules (`get_account_rules`). The rules are in
`rules.json`. If the file is damaged (`unreadable`), no new order goes out until the user sets the rules again
or removes them. That holds for each account separately, the others stay locked. The old file is then kept as
`rules.damaged.json`.

`history` returns the last `count` candles that began before `before` (seconds, server's clock),
ascending. `before: 0` means the latest ones. Fewer than `count` is allowed, for example on a weekend.
An empty result (`[]` or `null`) means that there is nothing older, the interface then stops asking.

Timeframes: `M1 M5 M15 M30 H1 H4 D1 W1 MN1`.

## Errors

Status 422 with `{"code": "…", "certificate": {…}}`, `certificate` only with the code `certificate`. The answer
never contains texts, the interface translates the code.

| Code | Meaning |
| --- | --- |
| `input` | invalid input or unknown symbol |
| `busy` | already logged in, or a login is running |
| `notFound` | server not in the directory |
| `setup` | `connection.conf` with the connection parameters is missing, incomplete or unusable; nothing was sent |
| `certificate` | certificate not confirmed; the password was not sent |
| `auth` | login refused; no further attempt |
| `timeout`, `network` | no answer, no connection |
| `loggedOut` | no session |

The `trade` calls return the codes from `ErrorCode` in `crates/api` instead.

`certificate`: `server`, `address` (host:port), `sha256` (64 hex characters, lower case), `subject`, `issuer`,
`notAfter` (RFC 3339), `validFor` (names that a public authority vouches for, otherwise `null`), `changed`
(a different one was confirmed before, or a publicly valid one was in use).

## Events

`GET /api/events` is a WebSocket with JSON text messages.

Interface to core: `{"symbol": "EURUSD", "timeframe": "M1"}` chooses the chart that the connection follows.
An empty `symbol` ends that. There is one chart for each connection. With `"background": true` the core does not
remember the chart as the one shown last, and it sends only `chart` on this connection.

`{"depth": ["EURUSD"]}` chooses the symbols whose market depth this connection shows, at most 4. The list replaces only
the one before of the same connection. An empty one ends it, and so does closing the connection. It outlives a logout
and another login. With more than 4 symbols the whole message is dropped and the list before stays. Nothing comes for
unknown symbols, and connections with `background` have no list. A message with `depth` and without `symbol` does not
change the chart, one without `depth` does not change the list.

Core to interface, at most every 100 ms, only with the parts that changed:

```
{ "state":  State,
  "quotes": [Quote],
  "chart":  {"symbol", "timeframe", "bars": [Bar]},
  "portfolio": Portfolio,
  "results": [OrderResult],
  "depth": [Depth],
  "plans": {"accountId", "plans": [Plan], "parts"} }
```

The first message always contains `state` and all known quotes. Several changes of the same quote
or the same candle are combined. `bars` is ascending and contains new and changed candles,
also the last but one that was corrected afterwards.

- `State`: `phase` (`loggedOut`, `connecting`, `online`, `reconnecting`, `failed`), `server`, `since`
  (Unix milliseconds of the last change), `error` (code, optional), `simulation`, `clockOffset`
  (seconds ahead of UTC, `null` until measured), `fromEnv` (login over `.env`), `certificate` (only if the
  login over `.env` is waiting for this certificate to be confirmed).
- `Env`: `server` (from `.env`, otherwise `null`), `openPermissions` (other users can read `.env`),
  `problem` (`.env` cannot be read or has errors).
- `Quote`: `symbol`, `bid`, `ask` (0 = not known yet), `digits`, `serverTime` (seconds, server's clock),
  `received` (Unix milliseconds, local clock). If a side is missing, the old side and the old
  `received` stay.
- `Bar`: `time` (begin in seconds, server's clock), `open`, `high`, `low`, `close`, `volume` (ticks).
- `Portfolio`: `accountId`, `currency`, `balance`, `credit`, `kind` (`demo`, `real` or `unknown`, only from what
  the server reports; treat `unknown` like real money), `blocked` (why no orders are possible: `readOnly`,
  `notHedging`, otherwise `null`), `positions` (with `unitValue`, the result for each 1.0 of
  price movement in the account currency), `orders`, both with `unknown: {sl, tp}` (`true`: the server does not tell
  whether the value is set, `sl` or `tp` is then `null`), `unclear` (orders without a known result, with `at`),
  `checking` (reported as filled but not listed as a position yet: the order with `ticket`, `filled`,
  `filledPrice`, `at` and `missing` if it is still missing after 10 seconds), `problem` (error code if
  `positions` and `orders` can be wrong, old or incomplete, otherwise `null`). Comes as a whole with every change.
- `results`: results of orders, also those cleared up later.
- `depth`: always whole books, only for the symbols of this connection. A newly chosen symbol comes at once.
- `plans`: what the program looks after for the user, `Plan` in `crates/manager`. Comes as a whole after connecting and
  with every change, as a message of its own.
- `rules`: the account rules of the logged in account and how it stands, `View` in `crates/app/src/rules.rs`. Comes as a
  message of its own after connecting and with changes, at most once a second, immediately for a warning or a lock.
  `status.days` is empty here, `rules/read` returns the days. `noted` changes with every new entry in the log.
- `Settings`: `server`, `symbol`, `timeframe`, `watchlist` and `watchlists` (lists for each server, key in lower case),
  `pine`, `layouts` and `analysis` (optional, see `settings/pine`, `settings/layouts`, `settings/analysis`).

**Server's clock:** the time of the broker, as if it were UTC. It is not converted anywhere.

## Market depth

```
Depth:       { "symbol", "state", "bids": [{"price", "size"}], "asks": [...], "time", "receivedAt", "corrected" }
DepthMoment: { "at", "time", "known", "bids", "asks" }
```

- `state`: `waiting` (subscribed, nothing came yet; it stays so if the broker has no depth for the symbol), `live`
  (certain), `unknown` (waits for the whole book, which can take about 31 seconds), `refused` (the connection broke
  soon after subscribing, so nobody subscribes again before the next login).
- Only `live` has levels and times. Otherwise `bids` and `asks` are empty and `time` and `receivedAt` are `null`. One
  side can be empty although it is `live`. The best price comes first, and bid and ask can be the same.
- `size` is the server's number divided by 10^8. **Its unit is not confirmed: do not call it lots.**
- `time` is the server's clock. `receivedAt` and `at` are UTC by the clock of this computer. All are Unix milliseconds.
- `corrected`: how often a whole book was different from what the changes had led to.
- The core subscribes to what all connections and the AI want together. When that set changes, the symbols that stay are
  shown on, for 40 seconds at most without a whole book. If a whole book then turns out to be different, the server left
  something out, and until the next login they are `unknown` after every change until their next whole book. As long as
  somebody else still watches the same, nothing changes, and a symbol that nobody watches any more only leaves together
  with the next change.
- `Options::keep_depth` is that limit. Without it, every change makes all books `unknown`.
- History: every entry holds until the next one, and the same book does not come twice. `known: false` is a gap, and its
  `time` is derived from `at`. There is at most one hour, the last certain book of every second and the best 50 levels
  on each side, only in memory and only as long as somebody watches the symbol. To read on, pass your last `at` as
  `from` and replace everything from the first `at` of the answer on: the last book of a second can have changed.
- **Paper account and replay:** the depth is always the broker's of right now. It must not appear in a replay.

## Commands of an AI

`GET /api/remote` is a second WebSocket with the same checks. Over it the window carries out what an AI asks for over
MCP, see `crates/mcp/README.md`. The key of the AI opens neither it nor any call under `/api`.

- Program to window: `{"id", "name", "args"}`
- Window to program: `{"value": {"id", "value"}}` or `{"error": {"id", "error": {"code", "message"}}}` (certainly nothing changed) or
  `{"failed": {"id", "message"}}` (unexpected error, result unclear), and
  `{"focus": {}}` when the user uses it and `{"alert": {…}}` for an alarm.

## Behavior measured at a real server

- The clock of a broker's demo server was two hours ahead of UTC in December. Requests for the latest
  candles therefore have to end after "now in UTC", the core takes 24 hours more.
- `clockOffset` follows the latest tick: it becomes larger at once. It becomes smaller, for example at the change to
  winter time, only when for 60 seconds with at least 20 ticks none reaches the old offset any more. Breaks of more than
  5 seconds do not count, and symbols whose quotes always come delayed do not count at all. This is only checked in the simulator.
- Quote updates often contain only bid or ask, the other side is 0.
- A subscription does not bring the current quote, only new ticks. In a quiet market bid and ask of a
  symbol are therefore known only after some seconds (measured for EURUSD at night: after 8.7 s). Until then the
  core sends no market order and closes no position.
- Every subscription command replaces the whole list of symbols.
- Candles are made from the bid. The server's candle counts, ticks only bridge the time until the next comparison
  (every 10 seconds, at a new candle and after every reconnect).
- Answers with candles carry no id. So only one request runs at any time; after a
  timeout the core waits three seconds.

### Measured market depth

Measured on 2026-12-30 at a broker's demo server with EURUSD for four minutes. The layout is described in
`crates/lv-mt5/src/wire/depth.rs`. The recording is not in the repository, the test data has the same layout and is invented.

- Command 22 (a count and the symbol numbers, like the subscription to quotes) is answered with command 23: first the
  whole book, then changes that are added to the sizes before, and about every 31 seconds the whole book again. All 8 of
  those were the same as the book that the changes had led to.
- Bid and ask were the same after 245 of 891 messages.
- When something does not fit, the book is unknown until a whole one comes. An unreadable message makes all books
  unknown, and so does the end of the connection.
- If the connection breaks within 35 seconds after command 22 and it was not this program that ended it, the command is
  not sent again before the next login. Otherwise every new connection could break of it, too.
- A second command 22 with one more or one less symbol: in 4 of 4 rounds the changes of the symbol that stayed went on
  without a gap, and its next whole book was the same as what they had led to.
- The same again on 2026-12-31 with the same broker: 3 of 4 rounds without a gap, and one more without a gap with
  `Options::keep_depth` on. A longer recording (`mt5probe measure EURUSD --change-list GBPUSD`, 14 minutes, 66 changes of
  the list) had no gap, and all 27 whole books fit exactly.
- The recording shows the likely reason of the gap: 2 of 2062 changes had kind 0 instead of 2, one of them before the
  list changed at all. Exactly these two had 0 milliseconds in their time. Added like any other change they fit. So the
  kind seems to be two bits, 1 for a whole book and 2 for a time with milliseconds. All 34 books of kind 1 began
  with a level that clears the book, and none of kind 3 did. A kind 1 without it was not seen and is taken for a
  comparison at a full second.
- Not measured: the unit of the sizes, other symbols and brokers, an empty command 22, and what comes after an
  interruption.

### Positions and orders

Measured on 2026-12-29 at a broker's demo server with `mt5probe follow`, while trades were made on a phone, and
with `mt5probe trade-check`.

- In the answer to command 4 the positions stay as they were at the login, for the whole connection. New ones are missing,
  closed ones are still in it, a new stop loss is not. The open orders after them are current. The second part
  is concluded from the behavior with 30 orders and changes, not recorded directly.
- Command 3 (account) and 5 (history) are always current. In command 5 the finished orders come after the deals,
  also with their number before them.
- Command 10 comes unasked with every change, also by other programs. It contains one or more
  entries, each begins with kind, running number and operation (4 bytes each):

  | Kind | Then | Operation |
  | --- | --- | --- |
  | 0 open order | order (356) | 0 new, 1 changed, 2 gone |
  | 1 order in the history | order (356) | 0 |
  | 2 deal | deal (356), position afterwards (344), account values (48) | 0 with a deal, 1 only stop loss or take profit |

  A closed position has 0 lots. The numbers count for all accounts of the server, gaps say nothing.
- Command 19 confirms orders, also those of other programs, with the whole order.
- The list consists of the number of positions, the positions (344 each), the number of open orders, the orders
  (356 each) and 12 bytes for each position, all 0. Measured with up to three positions and three orders.
- A new login tells the stop loss and take profit that were set before, for positions and for open orders.
- A new limit, stop or stop limit order comes in one message as new and right again as changed. A
  change comes as changed, a cancellation as changed, gone and history.
- Command 19 confirms accepted limit, stop and stop limit orders with code 10009, but without a deal and without a price.
  Only a deal means that something was executed.
- A triggered limit order keeps its ticket, stop loss and take profit as a position. Measured with one order.
- When a part is closed, the rest keeps the ticket, stop loss and take profit.
- The change mostly comes before the confirmation with 10009, sometimes after it.
- Prices come back with rounding noise, 1.08326 as 1.0832600000000001. The core rounds them to 15 digits when reading.

Not measured yet and therefore only assumed. The simulator (`crates/sim`, `Config::like_broker`) behaves as
measured and otherwise as assumed, for every assumption there is a switch in `Trading` for the opposite:

| Assumption | Opposite | What the core then does |
| --- | --- | --- |
| A triggered stop limit is reported as a limit | `untold_activation` | cannot be recognized until the next login |
| Stop and stop limit orders trigger like limit orders | none | |

There are switches for what was measured as well, because other servers can behave differently:

| Measured | Opposite | What the core then does |
| --- | --- | --- |
| The extra bytes are at the end of the list | other values of `ListLayout` | reads them if exactly one reading fits and all extra bytes are 0, otherwise `unconfirmed` |
| Positions as of the login, orders current | `LiveList::Old`, `Current` | reads them |
| A new login tells stop loss and take profit | `stops_at_login: false` | known before: `unknown`. Otherwise it shows them as not set |
| Changed pending orders come with operation 1 | `PendingNews::Replaced`, `Odd`, `Untold` | reads them or logs in again |
| Cancelled and triggered ones also come as history | `PendingNews::Bare` | reads them |
| A triggered order keeps its ticket as a position | `fill_gets_new_ticket` | reads them |
| The ticket stays when a part is closed | `part_gets_new_ticket` | `unconfirmed` |
| The change comes before the confirmation | `confirm_first` | reads them |

Also assumed: response time and slippage in the simulator, the codes for refusals, and that stop loss and take
profit trigger with a deal like at closing. `cargo test -p lumenview-core --test random` plays through many random
actions and disturbances, repeatable with `SEED` and `STEPS`.

This is how the core reads: the list of the login counts once, then command 10 counts. Before every answer it compares the
result with the history (lots of every position from its deals, finished orders), with the confirmations from command 19 and
with the list, in case a server keeps it current after all. Lists and messages have to fit to the byte and every entry
has to be plausible, otherwise none of it counts. If something does not fit, the core logs in again, at most four times in
five minutes and never with two connections at once. If that does not help, the state is uncertain (`unconfirmed`). Its next
own attempt then comes after a minute, later after at most eight. "Reconnect" reads again immediately.

## Login over .env

If `MT5_SERVER`, `MT5_LOGIN` and `MT5_PASSWORD` are in the environment or in `.env`, in the current folder or
otherwise in the settings folder (only the first file found counts),
the core logs in once by itself at the start, except with `--no-env`. The account number and the password stay
in the core. An unconfirmed certificate holds the login until the interface calls `trust` and `login/env`.
After an error or `logout` there is no further attempt.

## What is stored

Until December 2026 the program was called TradingUI and the folder `~/.config/tradingui`. The first start moves it as
a whole to `~/.config/lumenview` and leaves a link at the old place, so that older builds use the same data and the same
lock. If the old program is still running, the folder stays where it is, and the start ends with a note about that.
If both folders exist, only the new one counts.

`~/.config/lumenview/settings.json` (mode 0600): `Settings` and confirmed certificates. Never the account number
or the password.

`~/.config/lumenview/orders.jsonl` (mode 0600): all new orders with their result, for each account id. If a
line in the middle is damaged, the program does not start, because it could otherwise send an order twice.

`layouts.json` next to it (mode 0600): the layouts. If the file is damaged, it becomes
`layouts.damaged.json` and the program starts without layouts.

`diagnosis.txt` next to it (mode 0600): what the server reports about positions and orders and what became of the
program's own orders, with times in UTC. Without account number, balance and credentials. From 2 MB on a new file begins,
only the last old one is kept as `diagnosis.old.txt`.

The folder `archive` next to it: recorded ticks and candles, see [archive.md](archive.md).

`mcp-token`, `ai.jsonl` and `ai-accounts.json` next to it (mode 0600): key and log of the AI access, see
`crates/mcp/README.md`.

`lock` in the same folder keeps the program locked while it is running. A second start ends immediately, because it
would log in once more and write the same files.
