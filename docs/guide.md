# User guide

How LumenView behaves in detail. What it is and how to build it is in the [README](../README.md).

## Starting and logging in

LumenView opens in a window of its own; closing it ends everything. A second start opens no further window. Interface and
core talk over `127.0.0.1`, and only this window gets access. Links to the web open in the normal browser.

The version without a window (`cargo build --release -p lumenview`, `./target/release/lumenview`) opens the interface in
the browser. It can only be reached from this computer and only with the link that the program prints at the start. The
link works once; `Ctrl+C` ends everything.

- The password stays in memory. Saved are only server, watchlist, the last chart and confirmed certificates in
  `~/.config/lumenview/settings.json`, and beside it a key for anonymous account ids. If you leave "Remember the account"
  on when logging in, the account number is added. The cross next to the account deletes it again.
- To find the address of the broker's server, the app sends the name you type to a directory of MetaQuotes and, if there is
  no answer, to `mt5.mtapi.io`, a service of somebody else.
- If the certificate does not fit the address of the server, the app asks before it sends the password.
- Chart and candles show the clock of the broker's server. At the bottom right you can choose another time
  zone for the time axis. The protocol does not say how far the server was from UTC in the past: if its clock fits the
  close of trading in New York, LumenView uses the daylight saving time there, otherwise today's distance.

### Connection parameters

Before the first login, `connection.conf` needs two keys and a user agent, which LumenView does not contain. The
[README](../README.md#connection-parameters) says how. Without them, the search for a broker and the login say that they
are missing. The simulation, which has its own invented key, works without the file.

### Automatic login

If the current folder or `~/.config/lumenview` has a file `.env` with `MT5_SERVER`, `MT5_LOGIN` and `MT5_PASSWORD`
(template: `.env.example`), the program logs in by itself at the start, once and without repeating after a failure. If both
files exist, only the one in the current folder counts. Environment variables of the same name come first. `--no-env`
turns this off. `.env` holds the password in plain text, `chmod 600 .env` protects it from other users of the computer.

## Chart

- Sixteen styles, from candles and Heikin Ashi to Renko, Kagi, Point & Figure, Footprint and Market Profile, with a linear,
  percent or logarithmic scale. Indicators and analysis always calculate with the real candles.
- The interface builds own timeframes like M10, H2 or W2 from smaller candles of the server. The analysis only knows the
  nine of the server and then takes the next smaller one, without EMA and VWAP. Several days are not possible.
- "Export" in the search (Ctrl K) saves candles, ticks, journal, events, setups and training data for own models as CSV or
  JSON.
- Up to five other symbols as lines in the same chart. Each begins at the left of the picture at the height of the price.
- Below the chart: periods from one day to all candles, and the jump to a date. Above: copy or save a picture, and the
  loaded candles as CSV.

## Trading

Market, limit, stop and stop-limit orders, stop loss and take profit, changing, deleting, and closing whole or in part.
Every order begins as a draft that shows the possible loss, and only leaves with "Buy now" or "Sell now".

- Orders go to demo and real accounts with hedging. Netting accounts, and logins with which the broker does not allow
  trading, are locked.
- The server says whether it is real money. Then "Real money" is in the header, in the order window and on every button
  that sends something. If the program does not know the kind of account, it tells you to treat it like real money. Trading
  has so far only been measured and checked in the simulation and on demo accounts.
- You can turn the confirmation off for each account. It is on by default.
- Every order is sent at most once. If the connection breaks meanwhile, the program looks for it on the account. If it
  finds nothing, the order stays listed as unclear until you have looked yourself.
- "BE" moves the stop loss of an own position to the entry at once. "Automatic" does that by itself from a certain profit
  on, follows with a trailing stop and closes parts at partial targets. It only runs while LumenView is running and logged
  in, and stops if somebody else changes the stop loss.
- "Templates" in the order window fill in a draft, for example "1 % risk, SL behind the last swing". Nothing is sent. A
  template can also bring break-even and trailing stop for afterwards.
- "Layout", "Open a chart in its own window" opens a window for a further monitor, up to four. It belongs to the layout and
  remembers place and size. Orders are only shown there, trading happens in the main window.
- The account menu at the top right switches to a remembered account. Only one is logged in at a time, and you enter the
  password every time. If an automatic management still runs on the old account, the program warns you before, because it
  then stands still.
- The journal below the chart shows the closed trades of a year with a note and a picture of the chart, and evaluates them
  by symbol, session and weekday. "Trades in the chart" draws entries and exits. If a position closes while its chart is
  open, the picture is added by itself. Notes and pictures are only on your computer, in `~/.config/lumenview/journal.json`
  and the folder `journal` beside it.
- Before it is sent, every new order is written to `~/.config/lumenview/orders.jsonl`, without the account number.

## Practice: paper account and replay

At the top right you choose the account for trading. In the paper account you trade with the prices of now, in the replay
you play the past candle by candle, in all open charts at once. Both are calculated only in the window, nothing goes to
the broker.

- The violet bar shows that you are not trading on the broker account, and what is open there right now.
- In the replay you begin with a click on a candle, at a date or at a random place. Period and comma go one step forward
  and back. A step back also takes back your trades.
- If a candle touches stop loss and take profit, the stop loss counts. Swap and margin are not calculated. The spread of
  the past is not known, so the replay uses that of now or the one you set.
- An AI that you have allowed to trade goes on trading on the broker account.

## An AI at the controls

An AI can operate the running LumenView over MCP: read everything, draw, and change charts, indicators,
Pine scripts and layouts. Click "AI" at the bottom right of the side bar and copy the command. It may only trade once you
allow it there for the account, at your own risk and without limits, unless you set some. The emergency stop is then in
the header. More in [crates/mcp](../crates/mcp/README.md).

## Pine Script

Indicators and strategies in Pine Script 5 and 6 run. Times in scripts (`hour`, `time`, new days) are the clock of the
broker's server, `volume` is the tick volume. Every change of the price calculates the script anew, so `varip` keeps
nothing between two ticks.

The editor suggests names while you type (Ctrl+Space also opens the list without letters) and shows below the code which
argument is next. "Debugger" shows which values the variables of the top level have and had at the candle under the
pointer, where a script stopped, and what it wrote with `log.info()`, `log.warning()` and `log.error()`.

Strategies are only calculated and send no orders. The test takes at least 5000 candles if the broker has that many, and
calculates in the currency of the price. In the settings you set spread, slippage, commission (also per lot) and the size,
in lots if you like, then with the leverage of your account. "Costs as at the broker" fills in the spread of now and the
commission of your paper account. The spread is the same over the whole test, swap is missing. If a script names a quantity
itself, these are units and not lots.

"Search" in the strategy tester tries up to 1000 combinations of the inputs on the first 70 % of the candles. The column "After" shows
what the best would have brought on the other 30 %. If the profit collapses there, the values only fit the past by chance.

Alarms from `alert()`, `alertcondition()` and the trades of a strategy are turned on in the list of indicators. They hold
for the open charts and only come while LumenView is open and the script is not hidden. Conditions of `alertcondition()`
only count once their candle is finished. After more than 15 alarms in 3 minutes the alarm of a script turns itself off.
