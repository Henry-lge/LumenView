# mt5probe

Tests whether MT5 brokers can be reached without an installed MT5. Uses the unofficial protocol of the web terminal.

```bash
mt5probe search <broker>                  # find names of servers
mt5probe reach MetaQuotes-Demo            # connection and certificate, without an account
mt5probe login --server <server name>     # log in and read data, without an order
```

It needs the [connection parameters](../../README.md#connection-parameters) in `connection.conf`, in the current folder or in
`~/.config/lumenview`.

Account number and password are asked for and not saved, or come from `MT5_LOGIN` and `MT5_PASSWORD`, also from `.env` in
the current folder. `MT5_SERVER` replaces `--server`.

If the certificate of the server cannot be verified, the login stops before the password is sent.
`--cert-sha256 <fingerprint>` accepts exactly this certificate, `reach` shows the fingerprint.

- `livecheck` measures clock, candles, records and reconnecting. `--records` only checks clock and records, `--candle`
  also compares a candle with the ticks for two minutes.
- `measure` reads fields on a demo account that nobody evaluates yet (last, volume, milliseconds, bytes 44 to 47 of the
  candles), and asks once for market depth. Where these fields are is an assumption from documentation by others until a
  measurement confirms it. For market depth one did, see [Measured market depth](../../docs/interface.md#measured-market-depth). Raw data only with `--raw`, and only for this computer.
- `appcheck` checks the core of `lumenview` without a window.
- `demo-order` opens and closes the smallest order. It only runs with `--confirm-demo-order` and only on servers that the
  directory marks as demo.
