# Opentern in LumenView

From https://github.com/ahaan-shah/opentern at commit
`7b0dd99cc9f5e53d7253f1bd95e526e13217258e`, MIT licence (`LICENSE`).
The Pine libraries in `crates/pine/libs` are under MPL-2.0, as their first
lines say.

Left out: the program itself, its other crates, the built-in studies, the
tests and the test scripts.

Changed:

- `Cargo.toml`: only the four crates that are here.
- `crates/core`: only the modules the engine needs, and so fewer
  dependencies. New: `now_ms` and `set_now`, because WebAssembly has no clock.
- `crates/pine/src/natives/mod.rs`: reads the time from `now_ms`.
- `crates/pine/src/lib.rs`: `compile` starts no thread on WebAssembly; without the
  test modules `hunt` and `tests`.
- `crates/pine/src/run.rs` and `natives/mod.rs`: an alert knows its line and
  whether it comes from an `alertcondition`.
- `crates/engine/src/broker.rs`: a spread. The bars are bids, so whatever buys is
  triggered and filled that much higher. Without one nothing changes.
- `crates/pine/src/lib.rs` and `natives/mod.rs`: `chart.bg_color` and `chart.fg_color`
  come from the `Env`, as the chart can be light.
- `crates/series/src/lib.rs`: without the built-in studies.
- `crates/series/src/study.rs`: a source input can also be `volume`, as in Pine.
- `rustfmt.toml`: new, so that `cargo fmt --all` leaves this copy alone.
