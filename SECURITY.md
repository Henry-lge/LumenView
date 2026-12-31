# Security

LumenView handles broker logins and can send orders. Please report a weakness privately, not in a public issue.

**How:** open the "Security" tab of this repository and choose "Report a vulnerability". Only the maintainer sees the
report. Say which version or commit you used, what happens and how to repeat it.

**Never include** passwords, account numbers, access keys, the files `connection.conf` and `mcp-token` or unedited files from
`~/.config/lumenview`.

Especially important:

- a password, account number or key that leaves the computer, or ends up in a file or a log
- an order that is sent without confirmation, twice, or to the wrong account
- a way around the permission, the limits or the emergency stop for an AI
- a plugin that gets out of its sandbox
- another web page or program that reaches the local interface

Fixes go to `main`. Older versions get none. This is a project without a company behind it, so there is no promised
response time and no reward.
