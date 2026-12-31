# Notes on this crate

It was written from a description of the protocol, version 2 of 2026-12-30,
the additions of the same day and of 2026-12-31, and from nothing else. This file lists what the
description left open.

## Keys
The key of the first exchange, the key of the directory and the identifier for
the directory have defaults, all in `src/defaults.rs`. `Access::connection_key`
and `DirectoryIdentity` replace them. The test servers use invented ones.

## Decisions
- **Logins without an answer.** `Terminal::open` logs in once and reports
  `LoginDropped` (hung up) or `NoAnswer`. While reconnecting, both are tried
  again without end, because a restarting server does the same. An answer that
  cannot be read counts like no answer.
- **An odd code in the answer to the login** is a final refusal if the account
  cannot be read afterwards, also while reconnecting. It could be how a wrong
  password looks, which must not be sent again and again. To be measured.
- **Failures before the login** (TCP, TLS, WebSocket, key exchange) all count as
  "address cannot be reached", so the next address is tried.
- **Pauses while reconnecting** start anew only after a connection that lasted
  more than 30 s. Otherwise a server that hangs up at once would see a login
  every moment.
- **Quotes.** Symbols of open positions are subscribed, too, without reports to
  the listener. A symbol that an order needs is subscribed until it is sent.
- **An unreadable list at the login** does not end the login. Prices still work,
  and `holdings` answers "not certain" if a new login does not help.
- **A message that cannot be read** makes the positions uncertain until history
  and list were compared. Neither of them shows a change of stops. So if the
  message may have been one while positions are open, a new login follows even if
  the comparison fits. That is every message that cannot be decrypted, and every
  command 10 with a deal entry or without readable entries. Without hedging it
  always follows, because volumes cannot be compared there. Such a login follows
  at most once a minute; until then the positions are not certain.
- **A position without its opening deal** is proven by the list of the login,
  minus the deals that closed a part since. A closing deal that neither a change
  nor an earlier history told about could be newer than the list, so it leads to
  one new login.
- **Stops that a new login does not show** are judged for positions and pending
  orders separately.
- **Changing a pending order** to "no stop" is refused while the server's own stop
  is unknown, because "none" could be a value that the caller never knew.
  `Terminal::revise_exactly` sends it.
- **The short answer (command 12)** carries no number. If the result came first,
  the next request waits up to 3 s for the short answer of the one before.
- **A code in the short answer that is neither success nor refusal** does not
  count. The result is waited for until 15 s are over.
- **Closing a position that is certainly gone** is refused without sending.
  On a netting account it would open a new one.
- **Instant execution without a known largest volume** is refused.
- **Cancelling** works even if a stop of the order is not known, since nothing of
  the order stays.
- **The history** may name symbols that are not in the symbol list any more.
  Finished orders only need a ticket.
- **Comparing volumes with deals** is done on hedging accounts only.
- **Depth** of a symbol counts as refused if the connection breaks within 35 s
  (`Access::depth_blame`) after its first subscription, even if data arrived already. That lasts until a
  new client is opened.
- **Books when the list of symbols changes** start anew by default. With
  `Access::keep_depth` those of symbols in both lists stay, within one connection.
- **Types of depth records.** Type 0 was seen twice among 2062 changes at one broker
  on 2026-12-31. It is a change whose time has no milliseconds. So the type is read
  as two bits: 1 = full state, 2 = time with milliseconds. Not seen, but expected
  from that: a check at a full second comes as type 1. A type 1 without the
  clearing level is therefore taken as a check, one with it as a new start, which
  never counts as a correction. Types above 3 make the book unknown.
- **Raw questions** (`Terminal::ask_raw`) refuse every documented command that
  trades, logs in, subscribes or has no answer. Unknown numbers are sent.
- **`current_price`** of a position follows the quotes; its `profit` is the last
  value from the server.

## Checked against a real server
An app with this crate traded on one demo account on 2026-12-30. No pending order
was reached by the price there, and `Access::keep_depth` did not exist yet.

The tests here do not show how a real server behaves. All of them use the server in `tests/support`, which behaves as the
description says. All data in the tests is invented.
