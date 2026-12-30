# Archive: ticks and candles on this computer

`crates/archive` keeps what the broker sends. Ticks exist only there: the broker has no history of them, and what nobody
recorded is gone. Candles can mostly be loaded again, but the archive also keeps them when the broker no longer has old
ones.

## What is recorded

- Ticks of every symbol whose prices are arriving (watchlist, open charts, positions), and those the user has turned on
  explicitly (at most 50 of them without a display). Never symbols that are turned off.
- Candles whenever the program gets them from the broker. Never the running candle.
- Only once the clock of the broker is known. The first price after the login can still be from Friday.
- `last` and `volume` are `null` as long as the server does not send them. A 0 from the server becomes `null`, too.
  Both are always `null` today.
- The server often reports only the side that has changed. The other one is then in the tick as it was before.

Recording never waits for the disk: a thread of its own writes every 5 seconds (candles every minute). A crash loses at
most these seconds. A failure to write never disturbs trading, it is in `Overview.problem`.

## Gaps

Every tick that something can be missing before names the reason in `gap`:

| `gap` | Meaning |
| --- | --- |
| `closed` | The program was not running |
| `connection` | no connection to the broker, logged in again, or the clock of the broker went back |
| `notFollowed` | nobody wanted the prices of this symbol, or the recording was off |
| `lost` | file damaged, disk or memory full |

Whoever calculates with directions must not compare a tick that has `gap` with the one before. The first tick of an
answer has no direction either, as long as its predecessor is unknown. Its `gap` says whether it follows on the tick
before the requested period. This way it can be read piece by piece without missing a gap.

For candles the archive remembers which times the broker has already been asked for. `candle_gaps` tells apart:

| `kind` | Meaning |
| --- | --- |
| `notStored` | never loaded or lost, the broker may still have them |
| `unusual` | the broker has none there, although there almost always is one at this time of the week |
| `holiday` | the same over 20 hours or more, probably a holiday |

Weekends and daily breaks repeat every week and are therefore no gap. That takes at least three weeks of candles, before
that nothing is reported as unusual. Single empty minutes in M1 do not count.

## Clocks

All times are milliseconds on the clock of the broker, as if it were UTC. `Tick.at` is in addition the arrival in UTC.
`Clock` converts between broker, UTC and Central Europe. `certain` is only `true` if the distance was measured at that
time. Otherwise it follows from the daylight saving time (USA, Europe or none) that fits all measurements. Without a
measurement there is no conversion instead of a guessed one.

If the clock of the broker goes back, for example at the change to winter time, the new distance is only certain after a
good minute. Until then nothing is recorded, afterwards the first tick has a `gap`. The hour before exists twice on the
clock of the broker, `Tick.at` tells them apart.

## Limits

`Limits` in `limits.json`: at most 20 GB (`megabytes`), ticks 365 days, candles without an end. The user can change
everything. If it gets too much, the oldest days of ticks go first, from all symbols together, never the last two days.
Candles are only deleted by `candleDays`, and only up to H1. If that is not enough, recording ends with `problem: full`.
If `limits.json` is damaged, nothing is deleted and nothing recorded until the user sets new limits.

## Folder

`~/.config/lumenview/archive` (folders 0700, files 0600), without the account number:

```text
limits.json
<server and account id>/clock.json      measured distances to UTC
                       /symbols.json    what the user has turned on or off
                       /ticks/<symbol>/20261229.lvt
                       /candles/<symbol>/M1-202612.lvc     M1 per month
                                        /H1-2026.lvc       M5 to H1 per year
                                        /D1-all.lvc        from H4 on all together
                                        /H1.known          which times have been asked for
```

Two accounts at the same broker have separate folders, as their spreads can differ. Prices of different sources never go
into the same series.

Imported tick files are under a source of their own, `import/histdata`, with times in UTC. A pause of more than five
minutes counts as a gap there, weekends do not. The replay plays them only where the own recording is missing, and names
the source. For that the core converts the times to the clock of the broker. For the time before the first measurement it
follows from the daylight saving time that fits (`certain: false`). Without any measurement the ticks stay out
(`placed: false`). Analysis and studies do not use imported ticks. The candles in the replay still come from the broker.

The files consist of blocks with length and checksum, see `crates/archive/src/block.rs`. New data is only added at the
end, a tick takes about 7 bytes. A damaged block costs only itself. Unknown kinds of blocks are skipped, so market depth
can be added later.
