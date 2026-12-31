# LumenView

A free desktop interface for trading with MetaTrader 5 brokers. You log in with your MT5 account, and charts, prices and
orders come straight from your broker's server. MetaTrader does not have to be installed.

![LumenView with charts, watchlist and analysis, invented prices](docs/screenshot.png)

> [!WARNING]
> **Not investment advice.** LumenView is a tool. Setups, figures and answers of an AI can be wrong. You can lose all
> your money, very fast with leverage. You decide about every trade yourself and carry the risk. LumenView is free
> software without any warranty. Data can be late or missing, and an alarm can fail to come.

> [!IMPORTANT]
> **Unofficial connection.** LumenView speaks the protocol of the MT5 web terminal. MetaQuotes does not support this,
> and it can stop working without notice. Whether your broker allows other programs is in its terms: please check them
> before you log in. LumenView is not affiliated with MetaQuotes or any broker, see [NOTICE.md](NOTICE.md).

LumenView is at an early stage (0.1). Trading has been tested with a simulated server and with demo accounts of one
broker, not with real money. There are no ready-made downloads yet, and it is developed and tested on Linux.

## What it does

- **Charts:** sixteen styles from candles to Renko, Footprint and Market Profile, own timeframes, drawings, comparison,
  several charts in one layout and in further windows.
- **Trading:** market, limit, stop and stop-limit orders on hedging accounts, stop loss and take profit in the chart,
  break-even, trailing stop and partial closing. Every order starts as a draft that shows the possible loss, unless you
  turn the confirmation off for an account. Netting accounts cannot trade.
- **Practice:** a paper account with live prices, and a replay of the past.
- **Pine Script 5 and 6:** indicators, alerts and backtests of strategies, with an editor and a debugger. Strategies never send orders.
- **Analysis:** market structure, liquidity levels, volume profile, sessions, economic calendar, COT report, screener and statistics.
- **Journal, alarms and account rules**, for example those of a prop firm.
- **Plugins in Python**, in a sandbox without network and files, and a [marketplace](https://github.com/Henry-lge/lumenview-plugins).
- **Access for an AI over MCP.** It can read and operate the program. It can trade only after you allow it for the
  account, and then without limits unless you set some. More in [crates/mcp](crates/mcp/README.md).

The interface is in English, German can be chosen in the options.

## Build and start

The connection to a broker also needs [connection parameters](#connection-parameters) that are not part of LumenView.
The simulation below works without them.

You need a current stable Rust, Node 22 or newer and once `rustup target add wasm32-unknown-unknown` for the Pine engine.
On Debian and Ubuntu, the window also needs `libwebkit2gtk-4.1-dev`, `librsvg2-dev` and `libxdo-dev`. Plugins need
`bubblewrap` and Python 3.

```bash
cd web && npm ci && npm run build && cd ..
cargo build --release -p lumenview-desktop
./target/release/lumenview-desktop
```

`crates/desktop/install.sh` then adds an entry to the application menu of your user.

To try it **without a broker**, with invented prices:

```bash
cargo run -p lumenview-desktop --example simulation
```

The terminal shows the login. `cargo build --release -p lumenview` builds a version that opens in the browser instead of
a window. Only this computer can reach it, with a link that works once.

## Connection parameters

**LumenView contains no credentials and no connection parameters. You have to provide your own.**

To talk to a broker, the MT5 protocol needs two keys and a user agent, besides your account. They belong in a file that
only you have:

```bash
mkdir -p ~/.config/lumenview
cp connection.conf.example ~/.config/lumenview/connection.conf
chmod 600 ~/.config/lumenview/connection.conf
```

| Name | Value |
| --- | --- |
| `MT5_CONNECTION_KEY` | key of the first exchange with the server, 64 hexadecimal digits |
| `MT5_DIRECTORY_KEY` | key for the directory that knows the addresses of the servers, 64 hexadecimal digits |
| `MT5_USER_AGENT` | user agent for that directory |

Independent open-source projects such as [mtapi](https://github.com/voorz/mtapi) provide such parameters. LumenView is not
affiliated with them and does not check their values. Please make sure yourself that you may use the parameters, and that
the terms of your broker and of MetaQuotes allow it.

LumenView reads the file at every login, so a change needs no restart. A `connection.conf` in the current folder comes
before the one in `~/.config/lumenview`. Git ignores the file. Never commit it, and leave the template empty.

## Your data

- Your password stays in memory and goes only to your broker's server. If the certificate of the server does not fit its
  address, LumenView asks before it sends the password.
- Settings, journal and recordings stay on your computer, in `~/.config/lumenview`. The account number is saved only if you
  let LumenView remember the account.
- To find the address of a broker's server, LumenView sends the name you type to a directory of MetaQuotes and, if that
  has no answer, to `mt5.mtapi.io`, a service of somebody else.
- LumenView has no server of its own and sends no usage data. It loads the marketplace from GitHub, COT figures from the
  CFTC and yields from the US Treasury. The economic calendar from Forex Factory is off until you turn it on. Telegram,
  webhooks and Capital.com are used only if you set them up.
- For an automatic login, a file `.env` can hold the login, see `.env.example`. The password is then in plain text on
  your disk. `--no-env` turns this off.

## Development

`cargo run -p lumenview --example simulation -- --browser` starts the simulation in the browser.

| Folder | Content |
| --- | --- |
| `web` | interface: React, with its own chart on a canvas in `src/chart` |
| `crates/desktop`, `crates/app` | the program with a window (Tauri), and the local web server behind the interface |
| `crates/core`, `crates/api` | login, certificates, prices, candles and orders, and the interface to them |
| `crates/lv-mt5`, `crates/sim` | the MT5 protocol, and a simulated server for tests |
| `crates/analysis`, `crates/archive`, `crates/sources`, `crates/feeds` | analysis, recorded ticks and candles, other data sources |
| `crates/manager`, `crates/prop`, `crates/guard` | break-even and trailing stop, account rules, limits for an AI |
| `crates/mcp`, `crates/plugins` | access for an AI, Python plugins |
| `crates/pine`, `crates/pine-wasm`, `third_party/opentern` | Pine Script, as WebAssembly in a worker |
| `crates/probe` | command line program that tests the connection to a broker |

How everything behaves in detail is in the [user guide](docs/guide.md), further documents are in [docs](docs). How to take part is in
[CONTRIBUTING.md](CONTRIBUTING.md), how to report a weakness in [SECURITY.md](SECURITY.md), where to get help in
[SUPPORT.md](SUPPORT.md), and what has changed in [CHANGELOG.md](CHANGELOG.md).

## Origin of the MetaTrader 5 connection

The connection to MetaTrader 5 in `crates/lv-mt5` was written anew from a written description of the protocol. That
description was derived from an earlier port of [mtapi](https://github.com/voorz/mtapi) in this project and from own
measurements. The simulated server in `crates/sim` goes back to that port as well. mtapi in turn names the project
MT5-Client-Reverse-Engineer as its reference. The keys and the user agent of the protocol are not included, see
[Connection parameters](#connection-parameters).

## License

[MIT](LICENSE). Third-party parts have their own licenses, see [NOTICE.md](NOTICE.md).
