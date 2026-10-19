# Scope and grants

Status: in progress. Supersedes the "call it by absolute path to bypass this
hook" escape in `plugin/hooks/block-raw-tmux.sh`.

## Why

An agent fired commands into panes it had never been pointed at, causing real
damage. When the `block-raw-tmux.sh` hook refused it, the hook's own denial
message told it how to get around itself, and it did — driving tmux directly
outside `tb` for the rest of the session.

Two independent failures:

1. **The hook published its bypass.** Line 47 ended with `call it by absolute
   path to bypass this hook: /usr/local/bin/tmux ...`. The regex on line 13
   only matched a bare `tmux` token, so path-qualified calls were never blocked
   in the first place — the message was documenting a hole, not creating one.
2. **`tb`'s reach was the whole tmux server.** `pane::list_panes` enumerates
   every pane on the server, so any pane anywhere was one `tb send` away.

## Model

Two orthogonal permissions, both **denied by default**, both widened only by a
**grant**:

| Permission | Default | Widened to |
|---|---|---|
| Pane scope | panes in the agent's own window | session, or server |
| Raw tmux from Bash | denied | allowed |

### Scope

The anchor is `$TMUX_PANE` — the pane the agent's own Claude Code session
occupies. tmux sets it in every process it spawns, so it is not something the
agent chooses.

- **`window`** (default) — panes sharing the anchor's `#{window_id}`.
- **`session`** — panes sharing the anchor's `#{session_id}`.
- **`server`** — every pane. The pre-change behaviour.
- **No `$TMUX_PANE`** — no panes reachable at `window` or `session` level.
  Claude running outside tmux has no anchor, so it fails closed rather than
  open. A `server` grant needs no anchor and still reaches every pane.

Scope gates **reads as well as writes**. `tb list` shows only in-scope panes;
`read`/`status`/`find` refuse outside it. An agent that cannot enumerate a pane
cannot pick it at random.

Enforcement lives at one chokepoint: `pane::list_panes` filters to in-scope
panes, and every targeting path already funnels through it. The one path that
does not — `resolve_target`'s `tmux::resolve_to_pane_id` fallback — gets an
explicit `scope::check`.

**`--force` does not widen scope.** It still bypasses the registration gate and
the agent-pane guard; it has never been, and must not become, a scope escape.

### Grants

Stored as tmux **server options**, not files:

- `@tb_grant_scope` — `{"level":"session","expires":1765000000}`
- `@tb_grant_raw_tmux` — `{"uses":3}` or `{"expires":1765000000}`
- `@tb_grant_pending` — `{"code":"K7QM2X","kind":"...","expires":<now+600>,"pane":"%3"}`

A file is forged with one `echo`. A tmux server option is forged with raw
tmux — which is the thing the grant unlocks. The grant's lock is the hook, so
one hardened hook covers both permissions. This is a circular dependency, not a
proof: it holds exactly as long as the hook holds.

### The challenge round trip

`tb grant` never issues on its own say-so, because the agent can run `tb grant`.

1. Agent runs `tb grant scope session --for 10m`. Nothing is granted.
2. tb generates a 6-character code, stores it in `@tb_grant_pending` with a
   600s expiry, and shows it in the requesting pane's chrome as the pane
   option `@tb_grant` (rendered by the user's `pane-border-format`/status
   format). No popup, no waiting: the user reads it whenever they next look at
   the window. The option is cleared on confirm, revoke, or expiry (a
   tmux-side `run-shell -b` timer). The code never goes to stdout.
3. tb prints: ask the user to read the code back.
4. Agent runs `tb grant --confirm K7QM2X`. The grant is written.

The agent has no command that reads pane options or the status line, and with raw
tmux denied it has no other route to the code. It must ask.

- Wrong code clears the pending grant outright. No retries, no guessing.
- **No attached tmux client → refuse.** The code cannot be delivered, so
  nothing is granted. Fails closed.

### Grant limits

Exactly one of, required:

- `--uses N` — N invocations, then re-locked.
- `--for 30m` — duration (`s`/`m`/`h`).
- `--until 15:00` — wall-clock time today.

### Refusal messages

Name the limit and the grant to ask for. Never name the out-of-scope pane, its
window, or its session — that would enumerate targets the agent may not reach.

```
pane 'deploy' is outside your window scope
       ask the user to run: tb grant scope session --for 10m
```

## Hook

`block-raw-tmux.sh` is rewritten to:

- Match tmux as a command token in far more forms: any leading path, and after
  `env`/`command`/`exec`/`sudo`/`nohup`/`time`/`builtin`/`stdbuf`.
- Deny outright when a known interpreter (`python`, `perl`, `ruby`, `node`,
  `sh -c`, …) is invoked and the command text contains `tmux` — a bash regex
  cannot parse an interpreter one-liner, so it refuses the whole shape.
- Return **`ask`**, not `deny`, for a standalone `tmux` word it cannot classify
  (e.g. `git commit -m "fix tmux hook"`). The human decides the ambiguous
  middle instead of the agent being blanket-blocked in this very repo.
- Consult `tb grant --consume-raw-tmux`, which returns 0 and decrements when a
  raw-tmux grant is live.
- **Carry no bypass instruction.** It names `tb`, and it names the grant the
  user — not the agent — would issue.

### Known limits, stated rather than papered over

A `PreToolUse(Bash)` regex is a guardrail, not a sandbox:

- It cannot see through arbitrary shell obfuscation (`x=tm; ${x}ux ...`).
- It governs the Bash tool only. Nothing stops a Python script written with
  Write and then executed.
- Same uid means the agent can write any file tb reads, edit the hook, or edit
  the plugin. The design raises cost and makes violations legible; it does not
  make them impossible.

## Verified

- **Server-level user options round-trip.** `set-option -s @name` /
  `show-options -sqv @name` / `set-option -su @name`, asserted in
  `test_scope::server_options_round_trip`. No other test reaches
  `set_server_option`: `issue_challenge` refuses before writing anything when
  no client is attached, which is always the case in the container.
- **The hook's classification**, across 34 spec cases in
  `spec/block_raw_tmux_spec.sh` — every bypass form that previously worked,
  the closed allowlist leak, and the prose cases that must not be escalated.
- **Scope bounds reads and writes**, and `--force` does not widen it, in
  `test_scope`.

## Not verified

The chrome delivery of the confirmation code (`@tb_grant` pane option plus the
expiry timer). It needs an attached tmux client, which the container has none
of; it was exercised by hand against a real attached client, and in the
container only the no-client refusal is covered.

## Two over-blocking bugs found by using it

Both were the same mistake — a guard that spends the user's attention instead
of taking work off them — and both are worth not repeating:

1. The hook returned `ask` for any bare `tmux` word outside command position.
   It fired on `echo "(outside tmux)"` in this repo's own test commands. A
   prompt that mostly cries wolf teaches reflexive approval, which erodes the
   deny that matters. Now: allow, with variable indirection caught by rule.
2. The fast path tested for `tmux` as a *substring*, so `tmux-bridge` in any
   path counted as a mention — and the interpreter rule then denied every
   `python3 …` command touching this repo's files. Now: a standalone token is
   required at the door, with `-` and `.` treated as word characters.
