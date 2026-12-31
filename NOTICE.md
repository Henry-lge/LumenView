# Third-party parts, data and trademarks

LumenView itself is under the [MIT License](LICENSE). These parts have their own licenses:

| Part | Where | License |
| --- | --- | --- |
| [mtapi](https://github.com/voorz/mtapi), ported from Go to Rust | `crates/sim` | MIT, [text](crates/sim/LICENSE-mtapi) |
| [Opentern](https://github.com/ahaan-shah/opentern), the Pine engine, modified | `third_party/opentern` | MIT, [text](third_party/opentern/LICENSE), [changes](third_party/opentern/CHANGES.md) |
| Pine libraries by TradingView, PineCoders and jdehorty, unchanged | `third_party/opentern/crates/pine/libs` | [MPL-2.0](https://mozilla.org/MPL/2.0/), [note](web/licenses/opentern-libs.txt) |
| [Lucide](https://lucide.dev) icons | `web/src/icons.tsx` | ISC and MIT, [text](web/licenses/lucide.txt) |
| [Inter](https://github.com/rsms/inter) | `web/src/fonts` | OFL-1.1, [text](web/licenses/inter.txt) |
| [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) | `web/src/fonts` | OFL-1.1, [text](web/licenses/jetbrains-mono.txt) |

Rust and npm packages are not in this repository. The build collects the license texts of everything that ends up in the
program, and the program shows them under "About LumenView". `deny.toml` lists the licenses that Rust packages may have.

## Connection parameters

LumenView contains no credentials and no connection parameters. You have to provide your own, see the
[README](README.md#connection-parameters).

## Data

The MIT License covers the code, not the data that LumenView loads. Prices, history and account data belong to your
broker or its suppliers, and its terms say what you may do with them. The same goes for the other sources:
[docs/data-feeds.md](docs/data-feeds.md) and [docs/external-sources.md](docs/external-sources.md).

## Trademarks

MetaTrader is a registered trademark of MetaQuotes Ltd. MetaTrader 5, MT5, MQL5 and MetaQuotes are also its marks. Pine
Script is a trademark of TradingView, Inc. All other names, including those of data providers, belong to their owners.
They are used here only to say what LumenView works with.

LumenView is an independent project. It is not made, checked, supported or endorsed by any owner
of these names, any broker or any data provider.
