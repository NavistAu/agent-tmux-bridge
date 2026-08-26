# Director-of-fleet grants

Status: DRAFT for user review. No build until the user approves — that review is
the genuine fork. Supersedes the standalone refresh-token sketch
(orch-reports/tmux-director-ec-bug5-options.md); folds it in under §4.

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
> §7 proposes *strengthening* it for the co-interaction case, never relaxing it.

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
role enforcement in v1.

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
fleet/session, dying with `td rm` or session exit, failing closed.

This is exactly an access/refresh split (§4): the **director grant is the
refresh credential**; short fleet-access grants are the access tokens minted
from it.

---

## 2. Identity: what carries the authorization

`td` is a CLI, not a daemon — there is no process to hold a capability. The
authorization must live in tmux state, under the same lock as every other grant
(server options + the raw-tmux hook, §5).

### The director grant

A server option, issued only by the challenge round-trip of `scope-and-grants.md`:

```
@tb_grant_director = {
  "fleet_root":  "<label>",     # a td path prefix, e.g. "proj" or "proj/build"
  "director":    "%N",          # the anchor pane id authorized as director
  "expires":     <epoch>,       # long; the refresh horizon (§4)
  "issued":      <epoch>
}
```

Two facts bind it:

- **`fleet_root`** — a `td` label prefix. The fleet is every `td` object whose
  path is label-under this root (`proj`, `proj/build`, `proj/build/w0`…).
- **`director`** — the `$TMUX_PANE` of the orchestrator session authorized at
  the ceremony. `tb` admits fleet reach only when the caller's own anchor equals
  this.

  **Spoofing risk — worse here than for plain scope, do not wave it away.**
  `$TMUX_PANE` is a caller-supplied env var (`TMUX_PANE=%3 tb …`), and it is the
  key for *two* things at once: scope's anchor (`scope.rs` `anchor_from`) **and**
  the freshness view's owner (`view.rs`'s `anchor` field, `freshness::mine_for`).
  So spoofing the director's anchor would inherit both the fleet reach **and**
  the director's already-"looked" views — defeating scope and freshness together
  in one move. Today that only leaks one window's worth; under a fleet grant it
  leaks the whole fleet. This makes a **stronger director-identity proof a real
  requirement, not an optional nicety** (open question 4): e.g. bind the grant to
  the director session's `CLAUDE_PID`/registry entry (as `session.rs` already
  resolves peers) and have `tb` verify the caller's live session identity, not
  just the env var. Flagged as the model's sharpest unresolved risk.

### How `tb` decides "target is in my fleet"

The operational gate is a live **fleet-access grant** (the short-lived token
minted from `@tb_grant_director`, §4) — *not* the director grant directly, which
reaches nothing itself. When a fleet-access grant for `fleet_root` is live and
`caller_anchor == director`, a target pane is **in scope** iff its **pane id is
attested in the fleet registry** for `fleet_root` (§3). The registry — not the
pane's `@tb_name` label — is authoritative, because the label is forgeable (§3)
and because `tb` reads pane-level options at its `list_panes` chokepoint but does
**not** read the session/window `@td`/`@td_w` options there (`pane.rs`). The
`@tb_name` path is carried for display and for the label-under-`fleet_root`
sanity check, not as the gate.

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
@tb_fleet_<root> = { "%1", "%3", "%7", ... }   # attested member pane ids (%N)
```

- When `td` **creates** an object *under a live director grant for that root*,
  the new pane's id is added to `@tb_fleet_<root>`. Created ⇒ attested ⇒
  *eligible for reach* (actual reach still needs a live fleet-access grant, §4).
- A raw `tmux set-option @td …` sets the *label* but **not** the registry entry.
  Adopted-by-label ⇒ not attested ⇒ **not eligible, never reachable**. `td list` may show it as
  `foreign`/`unattested`, but the director cannot drive it.
- To bring a **pre-existing** object into the fleet, the human re-runs the
  ceremony (proposed `tb grant adopt <path>` — new vocabulary, §8), which is what
  authorizes adding that id to the registry. Adoption is a human act, by
  construction.

**Who writes the registry — keep `tb` the sole grant-state writer (HIGH from
review).** Grant state is higher-privilege than the plain `@td`/`@tb_name`
*labels* `td` already sets (`tmux_topo.rs`). Making `td` write grant state
directly would add a second trusted writer — a new trust root, which §5 forbids.
So the registry write goes **through `tb`**: `td`, at creation, calls `tb` to
attest the new pane, and `tb` writes `@tb_fleet_<root>` **only if** a live
director grant for that root already exists. `tb` stays the one binary that
writes grant options; `td` merely requests attestation within an
already-authorized fleet. Forging the registry still needs raw tmux, hook-denied
from the agent's Bash exactly as `@tb_grant_scope` is (§5).

Open question for review: registry keyed per-root (`@tb_fleet_<root>`) vs. a
single `@tb_fleet` map of id→root. Per-root is simpler to revoke by fleet; the
single map is easier to enumerate. Leaning per-root.

---

## 4. Renewal: the director grant is the refresh credential

Folds the refresh-token sketch under the fleet model. Two credentials:

- **Access** = a short-lived fleet-access grant, TTL ~10–15m — the only thing
  that actually gates ops. It is **not** an overload of today's `@tb_grant_scope`:
  that grant is a single global `level` from the closed set `window|session|
  server` (`scope.rs` `ScopeLevel`, `grant.rs`), with no "fleet" member and no
  place for a root label. Fleet access needs a **new representation** — either a
  new `ScopeLevel::Fleet { root }` variant threaded through `Scope::contains`, or
  a distinct option `@tb_grant_fleet_access = {"root":…,"expires":…}`. The spec
  does not pick one; it only records that reusing the existing scope level is
  wrong.
- **Refresh** = `@tb_grant_director` (§2). Long-but-bounded, revocable, mints
  access, reaches nothing itself.

**Auto-renewal (no human):** on any scoped op, if the access grant has lapsed but
a live director grant exists, `tb` silently mints a fresh short fleet-access
grant — *after* re-checking, and **failing closed** if any check fails:

- a client is attached **and viewing the director's window** — matching the
  existing challenge rule (`tmux.rs`'s client check requires a client on the
  requesting pane's window), since for a *silent* renewal "any client somewhere"
  proves too little (review LOW);
- the `director` anchor pane still exists and is a live session;
- the fleet root still exists (`td rm` of the root ⇒ no renewal ⇒ reach drains);
- the director grant is unexpired and unrevoked.

**Each renewal is a re-evaluation checkpoint** — its real advantage over simply
allowing `tb grant scope … --for 24h`, which can re-check nothing mid-life.

**Lifetime / fail-closed:** the director grant dies at the earliest of its
absolute `expires`, `td rm` of `fleet_root`, or director-session exit. Reach then
drains to the window default within one access-TTL. `tb grant revoke director`
clears it immediately.

---

## 5. Forge-resistance: one lock, unchanged

Everything above is a **tmux server option** — `@tb_grant_director`,
`@tb_fleet_<root>`, the access grant, the denylist (§6). Nothing is a file. The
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
  the human reads a popup code and the agent may type the `--confirm`, exactly as
  `scope-and-grants.md`'s challenge already works (it is the *code*, not the
  keystroke, that is human) — or done from the human's own shell. `tb` refuses a
  bare agent-context remove.
- **Raw-tmux carve-out (review HIGH):** a live raw-tmux grant must **not** unlock
  deny removal. The `block-raw-tmux` hook today allows any raw tmux while a
  raw-tmux grant is live (`tb grant --consume-raw-tmux`, `block-raw-tmux.sh`),
  which would let an agent `set-option -u @tb_deny` around this gate. The hook
  must special-case `@tb_deny`: **no raw-tmux grant ever covers a `set-option`/
  `-u` touching `@tb_deny`.** Removal stays the deny-specific ceremony or the
  human's own shell — never a general raw-tmux grant.

**Visible-but-untouchable vs. invisible (to evaluate):** leaning
**visible-but-untouchable** — `td list`/`tb list` still show the pane as a
**display-only row flagged `denied`** (a name/kind/deny-flag line, never its
screen contents), so the orchestrator can reason about topology and route around
it knowingly, while every `tb` read-that-drives / drive / target-resolution
refuses it with a clear "denied by the user" reason. This is the resolution of
the enumeration question above: a flagged `list` row leaks nothing the deny is
meant to protect (no screen), whereas *reaching* the pane is blocked. Fully
invisible hides even the row — safer against information leak, but blinds the
orchestrator to why a slot is occupied. Trade-off is the user's call; flagged.

Labeling UX (whether the human types `td deny <path>` or `tb deny <pane>`) is
cosmetic — enforcement is `tb`'s either way. Leaning `tb deny` since `tb` owns
enforcement and the denylist is pane-level.

---

## 7. What stays load-bearing (per §0) — and the one guard that must change

- **Freshness** gates every write independently of scope. In-fleet does not mean
  writable-now. Unchanged.
- **`--force`** still never widens scope, and now also never overrides a deny.
- **Agent-pane guard — needs a scoped read carve-out (review HIGH).** Today
  `send`/`read`/`run`/`start`/`watch`/`submit` all refuse on a pane resolved to
  another live Claude session, naming the peer for `SendMessage` (per the tb
  SKILL). But §0.5's motivating case *is* the director **reading** a worker's
  agent pane to spot a stall — so "the agent-pane guard stays exactly as today"
  would block the whole point. The resolution keeps driving locked and opens only
  monitoring: for the **director**, on a pane in **its own fleet**, the
  *read-only* verbs (`read`/`watch`/`status`) are **admitted** on an agent pane
  for stall-detection; the *driving* verbs (`send`/`run`/`start`/`submit`/
  `signal`) stay refused with the SendMessage pointer, unless the rare unstick
  goes through the ordinary `--force` path a human would use. Reads reveal the
  stall; messaging (or a deliberate `--force`) clears it. This is the single
  guard this work must loosen, and it loosens **reads only**, **fleet-scoped**,
  **director-only**.

### Proposed freshness sizing (for monitoring/unsticking, §0.5)

The pane channel is read-dominated: many reads to detect a stall, rare surgical
writes to clear one. Size the guard to that, not to driving:

- **Reads are cheap and safe** and are the common case — a director peeking a
  worker for a stuck state must not be made expensive or refused; that would
  defeat the motivating case. Scope gates *whether* it may read; freshness does
  not gate reads.
- **The rare unsticking write** (answer a dialog, send a key) is where the guard
  earns its keep. It still passes the existing compare-and-swap: the director
  read the stuck screen, then writes against exactly that screen.
- **Human-actively-typing back-off is one factor, not the centerpiece.** As an
  *additional* refuse-condition on writes: if the target is the attached client's
  active pane or shows recent input activity (`#{pane_active}`, `#{pane_in_mode}`,
  last-activity timestamp), refuse the write with "a human is on this pane right
  now" and make the director re-read. This matters most for planner panes (§0.5)
  and is additive to compare-and-swap, never a replacement. A keystroke-level
  signal needs a daemon and is out of scope; the tmux-native signals above are
  enough for a back-off heuristic.

The net: fleet reach makes *reading* a worker possible (the point); the write
path stays as strict as today, plus a human-present back-off tuned to the
shared-console reality.

---

## 8. Open questions for the user (the review fork)

1. **Denied-pane visibility** — visible-but-untouchable (lean) vs. invisible.
2. **Registry shape** — per-root `@tb_fleet_<root>` (lean) vs. one id→root map.
3. **Director lifetime cap** — is there an absolute max (e.g. 24h) on top of
   fleet/session lifetime, or is fleet/session lifetime the only bound?
4. **Director-identity proof** — §2 treats a stronger proof than bare
   `$TMUX_PANE` as *required* (spoofing compounds scope with the director's
   freshness views). The open part is *which*: bind the grant to the director
   session's `CLAUDE_PID`/registry entry and have `tb` verify live-session
   identity (lean), or a different mechanism. This is not "accept vs. invest" —
   §2 has settled that investing is needed; the question is the form.
5. **Freshness strengthening** — in scope for this work, or a separate follow-up?
6. **Multi-director and multi-fleet** — a single `@tb_grant_director` option
   holds one fleet; a second `tb grant director` would overwrite it (review
   MEDIUM). Options: key the grant per-root (`@tb_grant_director_<root>`, matching
   the per-root registry) to allow concurrent fleets, and/or allow several
   director anchors per fleet (an orchestrator + a human console). Leaning
   per-root grants, one director anchor each.
7. **Role-based auto-deny** — should a `planner`-role pane be denylisted for
   fleet *writes* automatically on creation (readable for stall-detection,
   undrivable), or is deny always an explicit human act? Leaning
   auto-deny-writes for planners, since that matches the shared-console intent.

## A note on vocabulary

The command names here — `tb grant director`, `tb grant adopt`, `tb grant revoke
director`, `tb deny add`, and deny removal by ceremony — are **proposed**, not
existing `tb` subcommands. Only the tmux option names (`@td`, `@td_w`,
`@tb_name`, `@tb_ns`) and the existing grant mechanics are current;
`@tb_grant_director`, `@tb_grant_fleet_access`, `@tb_fleet_<root>`, and `@tb_deny`
are new state this spec introduces. Naming is settled at build time, not here.

## Verdict (draft)

The grant design is sound and this extends rather than dilutes it: fleet reach
attaches to `td`-*created* membership (attested in a hook-locked registry, not a
forgeable label), authorized once as a refresh-style director grant that mints
short liveness-checked access, with a set-only user denylist that beats every
grant. Scope widens; freshness does not. Ready for user review; no build until
the review fork is resolved.
