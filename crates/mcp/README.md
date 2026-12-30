# AI access over MCP

Over this server an AI operates the running LumenView: it reads quotes, candles, account, positions and deals,
controls the open window and can trade. It runs in the process of the app at `http://127.0.0.1:47615/mcp` and uses
its login. The AI sees neither the password nor the account number.

## Connecting

In LumenView, click "AI: …" at the bottom right and copy the command for Claude Code. It contains the address and the
key and stays valid after a restart. Other programs need Streamable HTTP and the header
`Authorization: Bearer <key>`, the key is in `~/.config/lumenview/mcp-token`. `--ai-port <n>` changes the
port, `--no-ai` turns the access off. If the port is taken, the app starts without AI access and says so in the terminal.

## What the AI can do

| Area | Tools |
| --- | --- |
| Read market and account, trade | quotes, candles, symbols, account, positions, orders, deals, send, change, cancel and close orders |
| Account rules | `get_account_rules`: the user's rules for the account, for example of a prop firm, how things stand and why new orders are locked. Read only |
| Wait live | `wait_for_events`: price above or below a value, new candle, orders, positions, Pine alerts, a new situation in the analysis |
| Charts | `get_workspace`, `get_chart_image`, `show_chart`, `change_look`, `change_theme`, `compare_symbols`, `show_range`, `arrange_charts` |
| Analysis | `get_analysis` (all cards of the analysis page), `get_overlays` (everything it can draw), `get_market_events` (what happened in the last up to 30 days, filtered by kind and timeframe), `run_study` (24 more tools, see [analysis-tools.md](../../docs/analysis-tools.md)), `change_overlays` |
| Archive | `get_recordings` (what is recorded), `get_recording_gaps`, `get_ticks`, `set_recording`. Only the user can delete and set limits |
| Market depth | `get_depth`: the order book of a symbol and its history. It subscribes by itself, until ten minutes after the last call, for at most four symbols |
| Connection | `get_connection` (response time of the server, now and in the last hour, and ticks per second) |
| External sources | `get_sources`, `get_cot` (COT report), `get_rates` (US10Y as a daily value, and US10Y, VIX and DXY of the broker if the user has chosen symbols), see [external-sources.md](../../docs/external-sources.md) |
| Drawings | `list_drawings`, `draw`, `change_drawing`, `remove_drawings` |
| Alarms | `list_alarms`, `add_alarm`, `change_alarm`, `remove_alarm` |
| Plugins | `list_plugins` (read only: only the user can install, allow and start them) |
| Journal | `get_journal` (closed trades, notes, evaluation by symbol, session, weekday or day), `set_journal_note`, `set_journal_tags`, `mark_history` (show trades in the chart) |
| Indicators and strategies | `add_indicator`, `change_indicator`, `remove_indicator`, `get_indicator`, `search_inputs`, `walk_forward`, `save_template`, `apply_template`, `delete_template` |
| Pine scripts | `list_scripts`, `get_script`, `save_script`, `delete_script` |
| Layouts and watchlists | `save_layout`, `open_layout`, `delete_layout`, `change_watchlist`, `delete_watchlist`, `start_screener`, `get_screener`, `get_calendar`, `get_data_sources` |

- The analysis is the one the user sees, with the user's risk rules. The AI cannot change these rules,
  only show and hide overlays and the page. It is calculated without an open window as well.
- Built-in indicators (market structure, levels, volume and others) are in `list_scripts` with `builtIn` and an `id`
  that begins with `lumen:`. `add_indicator`, `change_indicator`, `remove_indicator` and `get_indicator` work for them
  as for Pine scripts, for each chart and there at most once. `change_overlays` switches several of them
  at once in one chart, without `chart` in the active one.
- Everything from "Charts" on, except reading the analysis, needs an open, logged in window. If there are several, the one used last gets the commands.
- `show_chart` also takes timeframes that the broker does not have, such as M10 or H2. For the AI there are candles and
  analysis only in the nine of the broker. It gets to a date with `show_range`. Only the user sets the time zone, the
  countdown and the list of custom timeframes.
- `add_alarm` can do everything the app knows as alarms: price, lines, zones and notes in the chart, zones and setups of the analysis,
  indicators, new sweeps, CHoCH and BOS, a spread that is too high and the imbalance in the order book. The last one needs
  market depth from the broker. While none comes, the alarm has a `problem` in `list_alarms`.
- `list_alarms` also says whether alarms are read aloud (`spokenAloud`). Only the user can turn that on and off.
- `change_theme` switches between dark, light and system and sets the colors in the chart, like the page "Appearance".
- While the user prepares an order, still has to confirm a moved line or has a trading dialog open,
  the AI does not switch a chart. While the user holds a line, it does not change indicators and overlays either, because
  the price of the line depends on the scale. The AI then gets `notSent`. It never reaches drafts and "Without confirmation".
- MCP has no permanent stream of data to the AI. "Live" means that every answer is current, and that `wait_for_events`
  waits up to 50 seconds for the next event and misses nothing between two calls.
- If the window closes or reloads before it has answered, the tool says that the result is unclear.
- Drawings of the AI have an `id` with `ai-`, are marked in the app and can be deleted together.
- The AI cannot change a script that the user has in the editor right now.

Not reachable over MCP are login and logout, the permission, the limits, the emergency stop, order drafts in the chart, the
trading settings and where alarms are sent (Telegram, webhooks). There are no tools for them, and the key does not open the `/api` of the interface.

## Limits

Without permission the AI can only read. The permission counts for the logged in account, demo or real money, and ends at
logout and when the app quits. **After that there are no limits by default: the AI trades any symbol in any
size, also without a stop loss. Whoever allows it does so at their own risk.** Whether it is a demo account is shown at
the switch and, for the AI, in `isDemo` (`null`: unknown).

If you like, set limits of your own under AI access, each one separately. `crates/guard` uses them to check every order of
the AI before the core gets it. Empty means no limit, amounts are in the account currency:

| Limit | Meaning |
| --- | --- |
| Symbols | only the ones named |
| only with a stop loss | every order needs one, the AI may move it but not remove it |
| Size per order | in lots |
| Loss per order | at the stop loss, which is then required |
| Margin per order | estimated from the leverage of the account |
| open at once | positions and orders of the AI |
| Daily loss | including the risk of all open stops of the AI, so the stop loss is required |
| Price deviation | in points, for market orders |

Until December 2026 all limits were required and had defaults. Values from that time that still equal the default
no longer count. Others and the list of symbols stay until the user deletes them.

Always true:

- Limit, stop and stop limit orders count for the limits as if they were already filled.
  The calculation starts from the price of the order. Stop and stop limit orders have to be above the
  market for a buy and below it for a sell.
- Measured at a broker: an accepted pending order comes as code 10009 without a deal and counts as `placed`. A
  triggered limit order kept its ticket, stop loss and take profit. How stop and stop limit orders trigger has not been
  measured yet. So the ticket is not all that counts: if the deal names an order of the AI, the position belongs to the AI
  as well. If a deal cannot be matched, the AI opens nothing new until the user has checked.
- The AI changes and closes only what it opened itself. So it works only on hedging accounts: with
  netting, its order would merge with positions of others.
- An order of the AI counts as open until the broker has listed and removed it or a deal proves that it was
  closed. An outdated list therefore does not free any room for new orders. A new
  login brings current lists, measured at a broker for positions and pending orders.
- If it is not certain which positions and orders exist, the AI gets the error `unconfirmed`. Then certainly
  nothing was sent. It should try again shortly afterwards and tell the user after two minutes. Closing does not
  work during that time either, a stop loss that is set is at the broker.
- If a value for a set limit is missing, such as the tick value, the order is refused.
- If it is unclear whether an order was executed, it is never repeated. New orders are locked until the
  user has checked.
- If somebody closes a position of the AI by "close by" against another one, its share of the result cannot be
  read. For a daily limit, a loss then counts in full and a gain not at all, and until the user has checked, the AI can
  only reduce risk.
- The emergency stop immediately locks all actions of the AI on all accounts, also after a restart. Then it cancels the
  waiting orders of the AI, without a connection or with an uncertain state only later, also after a restart and after
  the stop is lifted. Until then there is no new permission on the account. Open positions stay, also without a stop loss,
  also one that came into being before the cancelling. A waiting order with an unclear result has no ticket, so the
  emergency stop cannot cancel it. The app names it, and the user has to check at the broker.
- If only the permission ends, waiting orders stay at the broker and can be filled. The app shows them and
  offers to cancel them.
- Every attempt is in the log before anything is sent.

Logging out and quitting the app only take the permission from the AI. The daily loss, its own tickets and the lock after
an unclear result are kept for the same account. This requires that the core always gives the same account the
same `accountId`. If the log is missing or damaged although the AI was already allowed to trade there,
the daily loss and its own tickets are unknown. With a daily limit, trading by the AI then stays locked until
a new day has begun at the broker and the user has checked the open positions. Earlier positions of the AI then no longer
count as its own, and an emergency stop has to be set again. A damaged file is kept under another
name. That the AI was already allowed to trade is stored apart from the log, in the settings of the app. Whoever deletes
both gets around the lock. The AI cannot do that over MCP, it has no access to files there.

Not covered: price gaps and slippage at the stop, also when a stop order triggers, and the commission of a new order can lift the loss above
the limit. The limits hold for the way over MCP. An AI program that may run any command on the
computer could also change the files of LumenView.

## Trying it without a broker

```bash
cargo build -p lumenview-mcp --example sim
claude mcp add lumenview-sim -- "$PWD/target/debug/examples/sim"
```

The simulation has invented prices and a position of somebody else that the AI cannot touch.

## Structure

- `crates/app/src/ai.rs` opens the port, creates the key, the log (`ai.jsonl`) and the list of accounts that were ever
  allowed (`ai-accounts.json`), and answers the calls `ai/…` of the interface, see `docs/interface.md`. If another
  process holds the log, the app starts without AI access.
- Commands to the window go over the WebSocket `/api/remote` (`src/ui.rs`, `web/src/remote`). Orders never go
  that way, only through `Guard`.
- Permissions end at logout, before every new login and when the app quits, not at a reconnect.
- The waiting time begins after the first refused `set_policy` with `historyLost`. `acknowledge` lifts the lock
  from the next day of the broker on, then a new permission is needed.
