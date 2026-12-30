# Python plugins

A plugin is a single Python file that calculates lines for the chart from candles. There are no orders for plugins.

```python
# /// lumenview
# {"id": "sma", "title": "SMA", "version": "1.0", "author": "Me", "license": "MIT",
#  "overlay": true, "rights": ["candles"],
#  "inputs": [{"key": "length", "title": "Length", "default": 20, "min": 1, "max": 500}]}
# ///

def calculate(bars, inputs):
    n = inputs["length"]
    values = [None] * len(bars)
    for i in range(n - 1, len(bars)):
        values[i] = sum(bars.close[i - n + 1:i + 1]) / n
    return {"plots": [{"title": "SMA", "color": "#4c8dff", "values": values}]}
```

- `bars` has the lists `time` (milliseconds, clock of the server), `open`, `high`, `low`, `close`, `volume` (ticks), and
  `symbol`, `timeframe` and `digits`. The last candle can still be running. `bars.trades` are your closed trades if
  allowed, otherwise `None`.
- It returns `plots` (at most 16, one value per candle each, `style` is `line` or `histogram`) and `levels` (at most 50,
  with `price`, `title`, `color`). `print` goes into the notes of the plugin.
- With `"card": true` in its head the plugin also shows a card in the analysis: `"card": {"says": "Calm", "rows":
  [{"label": "ATR", "value": 12.5, "tone": "warn"}], "lines": [{"title": "ATR", "values": [...]}]}`. At most 12 rows and 4
  lines with 2 to 500 values each, `tone` is `up`, `down` or `warn`. All of it appears as plain text, never as HTML or a
  link. With `"draws": false` it only has the card.
- The plugin starts anew for every calculation. It cannot remember anything.
- LumenView does not bring Python along and uses `/usr/bin/python3`. Packages like numpy work if they are installed for
  the whole system.

## What a plugin may do

It only gets what is handed to it. On Linux `bubblewrap` enforces that, not Python: no network, none of your files, no
credentials, no other processes, no processes of its own, at most 1 GB of memory and 10 seconds. It can read the
installed programs under `/usr`.

Without `bubblewrap`, if the system forbids the sandbox, or if it is not Linux, no plugins run.

A new plugin is off. Only you can turn it on, a connected AI cannot. The permission is for exactly the text that you have
seen. If the file changes, the plugin is off again.
