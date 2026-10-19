# Director-of-fleet grants

Status: Decided, ready to plan. The user's review fork is resolved in §8.
Supersedes the standalone refresh-token sketch
(orch-reports/tmux-director-ec-bug5-options.md); the review dropped its
access/refresh split entirely (§4).

Extends `scope-and-grants.md`. Read that first: scope, the challenge round-trip,
grants-as-server-options, and the raw-tmux hook lock are assumed here.

---

## 0. Threat model (read this first)

The incident that motivates all of scope/grants was **two** things, not one:

1. **Blind firing** — the agent drove a pane it had never looked at.
2. **Firing into a pane of unknown state** — a pane where the agent was **not
   the only interactor**.

Co-interaction is **not an edge case; it is the design intent.** The user drops
into project windows and talks to the agents directly — context-drops,
brainstorms, corrections — deliberately bypassing the orchestrator chain. So a
`td`-created pane is still a **shared-state** pane: the director does not own its
contents just because `td` created its frame.

The load-bearing consequence for everything below:

> **Fleet reach must not weaken per-write safety.** "Who may I reach?" (scope)
> and "may I write to it *right now*?" (freshness) are **separate gates**, and
> both always apply. This spec widens **only scope**. The read-before-write
> freshness gate (`crate::freshness`) stays exactly as load-bearing as today —
> §7 records *strengthening* it for the co-interaction case as a follow-up,
> never relaxing it.

A director grant answers *scope*. It never answers freshness. A pane that is
in-fleet and reachable is still refused a blind or stale write.

---

## 0.5 What pane reach is *for* (and the case that motivates it)

**Normal agent comms run over the messaging channel, not pane typing.** An
orchestrator reaches its Claude workers with `SendMessage`; `tb` already refuses
to drive an agent pane and names the peer instead. So the pane channel is **not**
the way the fleet drives its agents.

The reason to touch a Claude worker pane in-flight is **monitoring and
unsticking** — surfacing what messaging does *not* show. A worker halted on a
permission dialog, a `[y/N]` prompt, an editor left open, an OOM'd process — a
**stuck** state — is invisible over messaging (the peer isn't answering because
it *can't*). Inspecting the pane reveals it; a rare, surgical write unsticks it
(answer the dialog, send the key). This is **read-dominated**: many reads to
detect a stall, occasional targeted writes to clear it. The freshness guard (§7)
is sized to *that*, not to driving.

**Motivating case (live today):** the orchestrator (OPS) **cannot peek worker
panes at all.** Workers live in other windows, OPS is bound to window scope, and
no ceremony was ever run — so stall-detection by pane inspection is *currently
impossible for the one agent whose whole job is to notice stalls*. The td-fleet
authorization exists to fix exactly this: give the director read reach over its
own fleet so it can see a stuck worker, without handing it blanket server scope.

### Pane roles (name it now; enforcement may land later)

The emerging standard project window holds **two** agent panes:

- **Planner** — user-facing. The user types here (plans, context-drops,
  brainstorms). The fleet mostly should *not* write here.
- **Worker** — fleet-driven. Driven by `td`/messaging; the user mostly does not
  type here.

Scope and deny semantics may differ by role: a **planner pane is a natural
denylist default for fleet writes** (§6) — the director may *read* it to notice a
stall, but should not *drive* it, because that is the human's console. This spec
names the role concept so later work can attach policy to it; it does not require
role enforcement in v1 (planner auto-deny is deferred, §8).

---

## 1. Why a fleet grant at all

`scope-and-grants.md` bounds an agent to its own tmux window and makes widening
a human-gated, time-bounded, non-self-issuable ceremony. That is correct for an
ordinary agent, but hostile to a *legitimate standing orchestrator*: it manages
a fleet of panes across many windows/sessions continuously, so it re-hits the
ceremony at every grant expiry and goes dark each time (BUG-5).

The user's reframe: **`td` is the consumer/manager of the grant mechanism.** An
object `td` *creates* is, by construction, an object the orchestrator was
pointed at — creating it *is* being pointed at it. So reach should attach to the
`td` fleet automatically, and the human ceremony should collapse to **one**
authorization — "this agent is **director** of this fleet" — living for the
fleet/session, dying with the director pane or the session, failing closed.

The fleet **is** the tmux session: `td` already names a fleet by its session
segment (`set_pane_label` writes `@tb_ns` = the path's session segment). So
there is one director per tmux session, and everything below is keyed by
session. Nothing expires, so nothing renews: `tb` re-checks the whole chain on
every command (§4).

---

## 2. Identity: what carries the authorization

`td` is a CLI, not a daemon — there is no process to hold a capability. The
authorization must live in tmux state, under the same lock as every other grant
(server options + the raw-tmux hook, §5).

### The director grant

A server option per tmux session, issued only by the challenge round-trip of
`scope-and-grants.md`:

```
@tb_grant_director_<sid> = {      # <sid>: the numeric part of the session id $N
  "director":  "%N",             # the anchor pane id authorized as director
  "watermark": "%M",             # highest pane id in the server at issue (§3)
  "issued":    <epoch>
}
```

It is keyed by the tmux session **id** (`$N`), not its name: `td` suffixes the
live name on collision (`proj-2`) and `rename-session` changes it, while the id
is stable for the server's lifetime. One option per session gives one director
per session; issuing a new one for the same session replaces the old.

- **`director`** — the anchor pane of the orchestrator authorized at the
  ceremony. `tb` admits fleet reach only when the caller's own anchor equals
  this.

**The anchor is proven by process ancestry, not an env var.** Today the anchor
is `$TMUX_PANE` (`scope.rs` `anchor_from`), and the challenge code is shown on
that same env-derived pane (`grant.rs` `issue_challenge` calls
`scope::anchor()`). `$TMUX_PANE` is caller-supplied (`TMUX_PANE=%3 tb …`), and
it keys *two* things at once: scope's anchor **and** the freshness view's owner
(`view.rs`'s `anchor` field, `freshness::mine_for`). Spoofing the director's
anchor would inherit both the fleet reach **and** the director's
already-"looked" views — defeating scope and freshness together, across the
whole fleet. `CLAUDE_PID` is no better: it is also an env var.

So `tb` identifies the caller by walking its own process ancestry (parent pid,
then its parent, …) until it reaches a process that tmux reports as some pane's
`#{pane_pid}`. That pane is the caller's anchor. An agent cannot place its `tb`
process under another pane's process tree by setting a variable. A `tb` with no
pane in its ancestry (run detached, re-parented to init, or outside tmux) has no
anchor and fails closed, exactly as a missing `$TMUX_PANE` does today.

Because scope, the freshness-view owner and the challenge pane all key on the
anchor, this change hardens ordinary window scope and freshness too, not only
the director grant.

### How `tb` decides "target is in my fleet"

There is no separate access credential. On every command `tb` checks, in order:

1. the target is not denylisted (§6) — deny beats everything;
2. the caller's anchor (by process ancestry) is the `director` of some session's
   `@tb_grant_director_<sid>`;
3. that director pane is alive, and the session `$<sid>` still exists;
4. the target's pane id is in that session's attested registry (§3).

If all hold, the target is in scope. The registry — not the pane's `@tb_name`
label — is authoritative, because the label is forgeable (§3) and because `tb`
reads pane-level options at its `list_panes` chokepoint but does **not** read
the session/window `@td`/`@td_w` options there (`pane.rs`). The `@tb_name` path
is carried for display, not as the gate.

Reads-that-drive, target resolution, and writes are all gated by this membership
test at the same `list_panes` chokepoint window-scope already funnels through.
The **denylist (§6) is checked first and overrides membership**; a denied pane is
unreachable even in-fleet, though it may still appear as a display-only flagged
row in `tb list` (§6).

---

## 3. Adoption: creation confers reach, a label does not

**The trap (observed):** `@td`/`@tb_name` are ordinary tmux options. Anyone with
raw tmux can set them — yesterday a session was adopted with a single
`tmux set-option @td main`. If `tb` trusted the bare label, **self-adoption would
confer reach**: set the label, be in the fleet. That must never happen.

**The distinction we need:** an object `td` *created* (legitimate — creating is
being pointed at) vs. an object *adopted* by writing a label onto it after the
fact (must require the ceremony).

**Mechanism — a grant-owned membership registry.** Membership is authoritative
in a registry keyed by **pane id** (the `%N` form `tb` already reads at its
`list_panes` chokepoint — `@tb_name`/`@tb_ns` per `pane.rs`, *not* the session/
window `@td`/`@td_w` options, which live off the pane and which `tb` does not
read there):

```
@tb_fleet_<sid> = { "%1", "%3", "%7", ... }   # attested member pane ids (%N)
```

- When `td` **creates** a pane *in a session with a live director grant*, the
  new pane's id is added to `@tb_fleet_<sid>`. Created ⇒ attested ⇒ in reach
  (subject to the per-command checks of §2 and the deny of §6).
- A raw `tmux set-option @td …` sets the *label* but **not** the registry entry.
  Adopted-by-label ⇒ not attested ⇒ **not eligible, never reachable**. `td list` may show it as
  `foreign`/`unattested`, but the director cannot drive it.
- To bring a **pre-existing** object into the fleet, the human re-runs the
  ceremony (proposed `tb grant adopt <path>` — new vocabulary, see the note on
  vocabulary), which is what authorizes adding that id to the registry.
  Adoption is a human act, by construction.

**Who writes the registry — keep `tb` the sole grant-state writer (HIGH from
review).** Grant state is higher-privilege than the plain `@td`/`@tb_name`
*labels* `td` already sets (`tmux_topo.rs`). Making `td` write grant state
directly would add a second trusted writer — a new trust root, which §5 forbids.
So the registry write goes **through `tb`**: `td`, at creation, calls `tb` to
attest the new pane (§9), and `tb` writes `@tb_fleet_<sid>` **only if** a live
director grant for that session already exists. `tb` stays the one binary that
writes grant options. Forging the registry still needs raw tmux, hook-denied
from the agent's Bash exactly as `@tb_grant_scope` is (§5).

**The self-attestation hole, and the watermark that closes it.** `tb` cannot
tell whether an attest call came from `td` or from the agent typing the same
`tb` command: both run under the director's process tree, so both pass the
ancestry check. Left alone, the agent could attest any pane in the session —
including the human's pre-existing shells — and skip the adoption ceremony.

The fix uses a property tmux already guarantees: pane ids (`%N`) increase
monotonically and are never reused within a server's lifetime. At grant issue,
`tb` records the highest pane id in the server as `watermark`. It then attests
a pane only if all of these hold:

- the caller's anchor is the session's `director` (§2);
- the pane is in session `$<sid>`;
- the pane id is **above** the watermark — it was created after the human
  authorized the director.

Any pane at or below the watermark existed when the human ran the ceremony and
needs the adoption ceremony to join. What remains is a pane created after
issue, in the director's session, by something other than `td` — say the human
splits a window and the agent attests the new pane. That is the residual: the
watermark bounds attestation to panes born inside an authorized fleet's
lifetime, not to panes `td` itself made. The denylist (§6) is the human's tool
for a pane they want kept out.

A tmux server restart resets `%N` numbering, but it also wipes every server
option, so the grant and registry die with it and nothing aliases.

**Keeping the registry clean.** `td rm` removes the entries for the panes it
destroys (§9). `tb` also drops any registry id that no longer names a live pane
whenever it reads the registry, so a pane killed outside `td` does not linger.
Pane ids are never reused, so a stale entry cannot grant reach to a new pane,
but pruning keeps the option small and `tb list` honest.

---

## 4. Lifetime: no expiry, checked on every command

The earlier draft split the authorization into a long-lived director grant
(refresh) and short fleet-access grants minted from it (access), with silent
auto-renewal. The review dropped that split. There is no fleet-access grant, no
renewal, and no renewal-time client check.

The renewal existed to give the grant periodic re-evaluation checkpoints. The
per-command check of §2 does that on every command instead: caller is the
director by ancestry, the director pane is alive, the target is attested for
that session, the target is not denied. A checkpoint on every command is
stronger than one every ten minutes, and there is nothing to expire.

Fleet reach is also not a `@tb_grant_scope` level. That grant is a single
global `level` from the closed set `window|session|server` (`scope.rs`
`ScopeLevel`, `grant.rs`), with no place for a session-keyed registry. Fleet
reach is an additional admit path alongside the scope grant, not a new level.

**Lifetime / fail-closed.** There is no time cap. The director grant ends at the
earliest of:

- the director pane dying (the per-command liveness check fails at once);
- the tmux session `$<sid>` being removed (`td rm` of the session, or the last
  pane exiting);
- the user revoking it (proposed `tb grant revoke director`).

`tb` clears the grant and its registry when it finds either of the first two;
until then a dead director or missing session simply fails the check. Reach
falls back to the window default immediately, not after a TTL.

---

## 5. Forge-resistance: one lock, unchanged

Everything above is a **tmux server option** — `@tb_grant_director_<sid>`,
`@tb_fleet_<sid>`, the denylist (§6). Nothing is a file. The
`scope-and-grants.md` reasoning holds verbatim: "a file is forged with one
`echo`; a tmux server option is forged with raw tmux — which is the thing the
grant unlocks," so the `block-raw-tmux` hook is the single lock over all of it.
The circular dependency (the grant's lock is the hook) is unchanged: it holds
exactly as long as the hook holds, and the same-uid limits stated there apply
here too. **No new lock, no new trust root**: `tb` remains the *only* writer of
grant state — the membership registry included — with `td` merely requesting
attestation (§3), so the set of binaries trusted to write grant options does not
grow. That is the point of storing fleet state the same way.

---

## 6. Pane denylist: "do not touch", set-only by agents

The user can mark specific panes **do-not-touch** inside a session the fleet
otherwise owns — a pane they are actively using, a sensitive shell.

**Enforcement lives in `tb`** (the reach gate), and **deny beats everything** —
the default window scope, **any live scope grant (window/session/server)**, a
fleet grant, and `--force`. It is checked **before any grant is consulted**, on
every op that would *reach* the pane: reads-that-drive, writes, and target
resolution. (Display-only listing is the one exception — see the
visibility note below — so "checked at enumeration" means enumeration *for
targeting*, not a `tb list` row.)

```
@tb_deny = { "%7", "%9", ... }    # server option (pane ids, %N), same lock as §5
```

**Hard asymmetry (required):** an agent may **add** a deny but may **never**
remove or override one.

- **Add** (`tb deny add <pane>`): to keep add genuinely *self*-restricting
  (review MEDIUM), an agent may deny only a pane already in its own reach — its
  default window, any live scope grant (window/session/server), or its authorized
  fleet. A deny only ever *removes* reach, so the
  worst an agent can do is over-deny within reach it already had — a fail-safe
  the human clears — never gain reach. Denying beyond own reach is a
  director/human action.
- **Remove**: human-gated only. "Human-only" means gated by the code round-trip —
  the challenge code is shown in the requesting pane's tmux chrome (the
  `@tb_grant` pane option, valid 600s; issuing requires only that some tmux
  client is attached), the human reads it out, and the agent may type the
  `--confirm`, exactly as `scope-and-grants.md`'s challenge already works (it is
  the *code*, not the keystroke, that is human) — or done from the human's own
  shell. `tb` refuses a bare agent-context remove.
- **Raw-tmux carve-out (review HIGH):** a live raw-tmux grant must **not** unlock
  deny removal. The `block-raw-tmux` hook today allows any raw tmux while a
  raw-tmux grant is live (`tb grant --consume-raw-tmux`, `block-raw-tmux.sh`),
  which would let an agent `set-option -u @tb_deny` around this gate. The hook
  must special-case `@tb_deny`: **no raw-tmux grant ever covers a `set-option`/
  `-u` touching `@tb_deny`.** Removal stays the deny-specific ceremony or the
  human's own shell — never a general raw-tmux grant.

**Visible-but-untouchable (decided):** `td list`/`tb list` still show the pane as a
**display-only row flagged `denied`** (a name/kind/deny-flag line, never its
screen contents), so the orchestrator can reason about topology and route around
it knowingly, while every `tb` read-that-drives / drive / target-resolution
refuses it with a clear "denied by the user" reason. This is the resolution of
the enumeration question above: a flagged `list` row leaks nothing the deny is
meant to protect (no screen), whereas *reaching* the pane is blocked. Fully
invisible would hide even the row — safer against information leak, but it
blinds the orchestrator to why a slot is occupied. The user chose visible.

Labeling UX (whether the human types `td deny <path>` or `tb deny <pane>`) is
cosmetic — enforcement is `tb`'s either way. Leaning `tb deny` since `tb` owns
enforcement and the denylist is pane-level.

---

## 7. What stays load-bearing (per §0) — and the one guard that must change

- **Freshness** gates writes independently of scope. In-fleet does not mean
  writable-now. Unchanged. As the code stands: `send`/`run`/`start`/`submit`
  go through `freshness::guard`, which refuses a pane in a tmux mode
  (`#{pane_mode}` set) and then a never-looked, moved or unsettled pane.
  `signal` runs its own `freshness::check` instead: it refuses never-looked and
  moved, deliberately admits an unsettled pane (a pane that will not stop moving
  is why you send C-c), and does not check `#{pane_mode}`. `status` is not
  freshness-guarded at all.
- **`--force`** still never widens scope, and now also never overrides a deny.
- **Agent-pane guard — needs a scoped read carve-out (review HIGH).** Today
  `send`/`read`/`run`/`start`/`watch`/`submit` call `session::guard_agent_pane`,
  which refuses a pane resolved to another live Claude session and names the
  peer for `SendMessage`; `--force` overrides it, including for `read` and
  `watch`. `status` is deliberately not guarded (it is how a caller discovers
  the peer), and `signal` has no agent-pane guard. §0.5's motivating case *is*
  the director **reading** a worker's agent pane to spot a stall, so the
  resolution opens monitoring and keeps driving as it is: for the **director**,
  on a pane in **its own fleet**, `read`/`watch` are **admitted** on an agent
  pane without `--force`; `status` already is. The driving verbs
  (`send`/`run`/`start`/`submit`) keep refusing with the SendMessage pointer
  unless the rare unstick goes through the ordinary `--force` path a human would
  use. `signal` carries no agent-pane guard today and this spec does not add
  one, so an in-fleet `signal` is gated by scope, deny and its own freshness
  check. Reads reveal the stall; messaging (or a deliberate `--force`) clears it.
  This is the single guard this work must loosen, and it loosens **reads only**,
  **fleet-scoped**, **director-only**.

### Freshness sizing (for monitoring/unsticking, §0.5) — strengthening deferred

The extra back-off below is deferred to a follow-up (§8). It is recorded here so
that work starts from it.

The pane channel is read-dominated: many reads to detect a stall, rare surgical
writes to clear one. Size the guard to that, not to driving:

- **Reads are cheap and safe** and are the common case — a director peeking a
  worker for a stuck state must not be made expensive or refused; that would
  defeat the motivating case. Scope gates *whether* it may read; freshness does
  not gate reads.
- **The rare unsticking write** (answer a dialog, send a key) is where the guard
  earns its keep. It still passes the existing compare-and-swap: the director
  read the stuck screen, then writes against exactly that screen.
- **A pane in a tmux mode is already refused.** `freshness::guard` checks
  `#{pane_mode}` before freshness (copy-mode, a menu, a chooser), so that signal
  is not part of the follow-up.
- **Human-actively-typing back-off is one factor, not the centerpiece
  (deferred).** As an *additional* refuse-condition on writes: if the target is
  the attached client's active pane or shows recent input activity
  (`#{pane_active}`, last-activity timestamp), refuse the write with "a human is
  on this pane right now" and make the director re-read. This matters most for
  planner panes (§0.5) and is additive to compare-and-swap, never a replacement.
  A keystroke-level signal needs a daemon and is out of scope; the tmux-native
  signals above are enough for a back-off heuristic.

The net: fleet reach makes *reading* a worker possible (the point); the write
path stays as strict as today. A human-present back-off tuned to the
shared-console reality is the follow-up.

---

## 8. Decisions

The user resolved the review fork as follows.

1. **Identity is process ancestry.** `tb` identifies the caller by walking its
   own process ancestry to a process tmux reports as some pane's `#{pane_pid}`;
   that pane is the anchor (§2). Not `$TMUX_PANE`, not `CLAUDE_PID` — both are
   spoofable env vars. Because scope, the freshness-view owner and the challenge
   pane all key on the anchor, this also hardens ordinary window scope and
   freshness.
2. **One director per tmux session.** The fleet is the tmux session, which is
   how `td` already names a fleet. The `fleet_root` label prefix is dropped;
   the grant and the registry are keyed by session id
   (`@tb_grant_director_<sid>`, `@tb_fleet_<sid>`). This also settles the
   registry shape and the multi-fleet question: one grant and one registry per
   session, one director anchor each.
3. **No lifetime cap.** The grant ends when the director pane dies, the tmux
   session is removed, or the user revokes it (§4).
4. **Reach covers only panes `td` created.** "Creation confers reach, a label
   does not" (§3) stands. The self-attestation hole is closed by the pane-id
   watermark: `tb` attests only ids above the highest pane id recorded at grant
   issue. Pre-existing panes still need the adoption ceremony.
5. **No access/refresh split.** No short-lived fleet-access grant, no
   auto-renewal, no `@tb_grant_fleet_access`, no renewal client check. `tb`
   checks on every command: the caller is the session's director by ancestry;
   the director pane is alive; the target is in that session's attested
   registry; the target is not denied (§2, §4).
6. **Defaults accepted.** Denied panes stay visible in `tb list`, flagged as
   untouchable (§6). Freshness strengthening (§7) and planner-role auto-deny
   (§0.5) are deferred to follow-up work.

---

## 9. Required `td` changes

`td` (the `tmux-director` repo) creates every pane through `set_pane_label`
(`td/src/commands/add.rs`: the session's first pane, a new window's first pane,
and a split pane). Those labels are set with `.ok()`, so a failure is silent.
Attestation must not follow that pattern.

- **Attest after every create.** After each `set_pane_label`, `td` calls `tb` to
  attest the new pane id for its session (proposed `tb grant attest <pane>`).
  `td` is run by the director, so the call carries the director's ancestry and
  passes the §2 check, and the pane is new, so it is above the watermark (§3).
- **Fail loudly.** If `tb` refuses attestation, `td add` exits non-zero and
  names the pane and `tb`'s reason, rather than reporting `added` for a pane the
  director cannot reach. The one non-error outcome is a session with no director
  grant at all: `td` is also used without a director, so there `tb` reports
  "no director for this session" and `td` reports the pane as unattested in its
  JSON.
- **`td add session` makes a session with no director.** A new tmux session is a
  new fleet with no grant, and its first pane is created before any grant for it
  can exist, so it falls at or below any later watermark. Directing a session
  `td` creates therefore needs a director ceremony for that session and adoption
  of its first pane. The plan must decide whether that is acceptable or whether
  `td add session` needs its own path.
- **`td rm` removes registry entries.** When `td rm` destroys panes, it calls
  `tb` to drop their ids from the session's registry (`tb` stays the only
  writer). `td rm session` removes the session, which ends the grant (§4).
- **`tb` prunes dead ids.** Independently of `td`, `tb` drops registry ids that
  no longer name a live pane whenever it reads the registry (§3).

## A note on vocabulary

The command names here — `tb grant director`, `tb grant adopt`, `tb grant
attest`, `tb grant revoke director`, `tb deny add`, and deny removal by
ceremony — are **proposed**, not existing `tb` subcommands. Only the tmux option
names (`@td`, `@td_w`, `@tb_name`, `@tb_ns`, `@tb_grant`) and the existing grant
mechanics are current; `@tb_grant_director_<sid>`, `@tb_fleet_<sid>`, and
`@tb_deny` are new state this spec introduces. Naming is settled at build time,
not here.

## Verdict

The grant design is sound and this extends rather than dilutes it: fleet reach
attaches to `td`-*created* membership (attested in a hook-locked registry, not a
forgeable label, and bounded by a pane-id watermark), authorized once per tmux
session as a director grant that is re-checked on every command against a caller
identity proven by process ancestry, with a set-only user denylist that beats
every grant. Scope widens; freshness does not. Decided; ready to plan.
