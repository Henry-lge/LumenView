# Contributing

Bug reports, ideas and pull requests are welcome, in English or German. For a larger change, please open an issue first.
Report weaknesses in security as described in [SECURITY.md](SECURITY.md). The [code of conduct](CODE_OF_CONDUCT.md) applies.

## Set up

You need a current stable Rust with the target `wasm32-unknown-unknown`, Node 22 or newer and, on Linux, the packages
named in the [README](README.md#build-and-start).

```bash
cd web && npm ci && npm run build && cd ..
cargo run -p lumenview --example simulation -- --browser
```

The simulation has invented prices and needs no broker. The terminal shows the login. Please develop with it, or with a
demo account, never with real money.

## Before a pull request

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo test --workspace
cd web && npm run check && npm test
```

- Keep a pull request to one subject and say how you checked it.
- Code, comments, documents and commit messages are in English.
- Texts of the interface exist in German and English, see [docs/appearance-and-texts.md](docs/appearance-and-texts.md).
- A change to orders needs a test with the simulated server (`crates/sim`).
- A change that users notice gets a line in [CHANGELOG.md](CHANGELOG.md) under "Unreleased".
- No account numbers, passwords, values from `connection.conf`, server recordings or screenshots of a real account, neither in code nor in issues.
- No code from projects whose license does not fit MIT, for example GPL or AGPL. New third-party code belongs in
  [NOTICE.md](NOTICE.md).

Your contribution is published under the [MIT License](LICENSE).

Indicators, strategies and Python plugins for the marketplace go to
[lumenview-plugins](https://github.com/Henry-lge/lumenview-plugins).
