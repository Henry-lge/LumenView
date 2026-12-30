# The first code in the closed process. It takes away what is left before it
# runs the plugin. All of this is only the inner fence: the outer one is the
# system's, see sandbox.rs.
import os
import sys
import resource as r

# Whoever started the program may have left files open for all that follow.
os.closerange(3, max(r.getrlimit(r.RLIMIT_NOFILE)[1], 1 << 20))

for what, most in (
    (r.RLIMIT_AS, 1 << 30), (r.RLIMIT_CPU, 10), (r.RLIMIT_NPROC, 0), (r.RLIMIT_NOFILE, 64), (r.RLIMIT_FSIZE, 1 << 24), (r.RLIMIT_CORE, 0),
):
    r.setrlimit(what, (most, most))

import json
import math
import traceback

given = json.loads(sys.stdin.buffer.read())
# What the plugin prints is a note for its author and no answer.
answer = os.fdopen(os.dup(1), "w", encoding="utf-8")
os.dup2(2, 1)


class Bars:
    """Lists of the same length, the oldest candle first. The last one may be running."""

    def __init__(self, lists):
        self.time = lists["time"]
        self.open = lists["open"]
        self.high = lists["high"]
        self.low = lists["low"]
        self.close = lists["close"]
        self.volume = lists["volume"]

    def __len__(self):
        return len(self.time)


def plain(x):
    if x is None or isinstance(x, (str, bool)):
        return x
    if isinstance(x, dict):
        return {str(k): plain(v) for k, v in x.items()}
    if hasattr(x, "tolist"):
        return plain(x.tolist())
    if isinstance(x, (list, tuple)):
        return [plain(v) for v in x]
    x = float(x)
    return x if math.isfinite(x) else None


try:
    space = {"__name__": "plugin"}
    exec(compile(given["source"], "plugin.py", "exec"), space)
    bars = Bars(given["bars"])
    bars.symbol, bars.timeframe, bars.digits = given["symbol"], given["timeframe"], given["digits"]
    bars.trades = given["trades"]
    told = {"result": plain(space["calculate"](bars, given["inputs"]))}
except BaseException as e:
    lines = [f.lineno for f in traceback.extract_tb(e.__traceback__) if f.filename == "plugin.py"]
    line = e.lineno if isinstance(e, SyntaxError) else lines[-1] if lines else 0
    told = {"error": f"{type(e).__name__}: {e}"[:500], "line": line or 0}
json.dump(told, answer, allow_nan=False)
answer.flush()
