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
> §6 proposes *strengthening* it for the co-interaction case, never relaxing it.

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
refresh credential**; short scope grants are the access tokens minted from it.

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
  this. (Inherited limit: `$TMUX_PANE` is only as trustworthy as it is for
  today's scope — an agent that sets `TMUX_PANE=%director` in its command line
  spoofs the anchor. This model is no weaker than today's scope on that axis; it
  raises cost, it does not make impersonation impossible. Noted, not solved.)

### How `tb` decides "target is in my fleet"

On a scoped op, when `@tb_grant_director` is live and `caller_anchor ==
director`, a target pane is **in scope** iff **both**:

1. its `td` path (`@tb_name`, or `@td`/`@td_w` for session/window objects) is
   label-under `fleet_root`; **and**
2. it is **membership-attested** in the fleet registry (§3) — the label alone is
   not enough.

Reads, enumeration (`tb list`), and writes are all gated by this, exactly as
window-scope gates them today. Membership is checked at the same `list_panes`
chokepoint scope already funnels through.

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
in a registry, not in the display label:

```
@tb_fleet_<root> = { "%p1", "%p3", "%w0", "%s0", ... }   # attested member ids
```

- When `td` **creates** an object *under a live director grant for that root*, it
  writes the new object's id into `@tb_fleet_<root>` as part of the same
  operation that sets `@td`/`@tb_name`. Created ⇒ attested ⇒ reachable.
- A raw `tmux set-option @td …` sets the *label* but **not** the registry entry.
  Adopted-by-label ⇒ not attested ⇒ **not reachable**. `td list` may show it as
  `foreign`/`unattested`, but the director cannot drive it.
- To bring a **pre-existing** object into the fleet, the human re-runs the
  ceremony (`tb grant adopt <path>`), which is what authorizes writing that id
  into the registry. Adoption is a human act, by construction.

The registry is a server option, so forging it needs raw tmux — hook-denied from
the agent's Bash exactly as `@tb_grant_scope` is (§5). `td` writing it is
trusted for the same reason `tb` writing `@tb_grant_scope` is trusted: reach to
tmux is *through the trusted binaries or not at all*.

Open question for review: registry keyed per-root (`@tb_fleet_<root>`) vs. a
single `@tb_fleet` map of id→root. Per-root is simpler to revoke by fleet; the
single map is easier to enumerate. Leaning per-root.

---

## 4. Renewal: the director grant is the refresh credential

Folds the refresh-token sketch under the fleet model. Two credentials:

- **Access** = the existing short-lived `@tb_grant_scope`, but its "level" is the
  fleet (§2), TTL ~10–15m. It is the only thing that actually gates ops.
- **Refresh** = `@tb_grant_director` (§2). Long-but-bounded, revocable, mints
  access, reaches nothing itself.

**Auto-renewal (no human):** on any scoped op, if the access grant has lapsed but
a live director grant exists, `tb` silently mints a fresh short fleet-access
grant — *after* re-checking, and **failing closed** if any check fails:

- a tmux client is attached (per `scope-and-grants.md`'s "no client → refuse");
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
here too. **No new lock, no new trust root** — that is the point of storing fleet
state the same way.

---

## 6. Pane denylist: "do not touch", set-only by agents

The user can mark specific panes **do-not-touch** inside a session the fleet
otherwise owns — a pane they are actively using, a sensitive shell.

**Enforcement lives in `tb`** (the reach gate), and **deny beats everything** —
window scope, a fleet grant, `--force`. It is checked at **every op, including
reads and enumeration**, before any grant is consulted.

```
@tb_deny = { "%p7", "%p9", ... }    # server option, same lock as §5
```

**Hard asymmetry (required):** an agent may **add** a pane to the denylist
(`tb deny add <pane>` — self-restriction is always safe) but may **never** remove
or override one. Removal is **human-only**: the ceremony (`tb grant undeny`, code
round-trip) or the human's own shell (raw tmux, which is theirs to use). `tb`
refuses a remove issued in agent context regardless of any grant. Because the
option is hook-locked, an agent cannot raw-tmux its way around the refusal.

**Visible-but-untouchable vs. invisible (to evaluate):** leaning
**visible-but-untouchable** — `td list`/`tb list` still show the pane (the
orchestrator must reason about topology and route around it knowingly), but every
`tb` read/drive/enumerate-for-targeting refuses it with a clear "denied by the
user" reason. Fully invisible hides its existence, which is safer against
information leak but blinds the orchestrator to why a slot is occupied. Trade-off
is the user's call; flagged.

Labeling UX (whether the human types `td deny <path>` or `tb deny <pane>`) is
cosmetic — enforcement is `tb`'s either way. Leaning `tb deny` since `tb` owns
enforcement and the denylist is pane-level.

---

## 7. What stays exactly as today (non-negotiable, per §0)

- **Freshness** gates every write independently of scope. In-fleet does not mean
  writable-now.
- **Agent-pane guard**: a fleet pane running another live Claude session is still
  addressed by `SendMessage`, not driven.
- **`--force`** still never widens scope, and now also never overrides a deny.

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
4. **Anchor spoofing** — accept the inherited `$TMUX_PANE` trust level (lean), or
   invest in a stronger director-identity proof.
5. **Freshness strengthening** — in scope for this work, or a separate follow-up?
6. **Multi-director** — one director per fleet (lean), or may a fleet have
   several authorized director anchors (e.g. an orchestrator + a human console)?
7. **Role-based auto-deny** — should a `planner`-role pane be denylisted for
   fleet *writes* automatically on creation (readable for stall-detection,
   undrivable), or is deny always an explicit human act? Leaning
   auto-deny-writes for planners, since that matches the shared-console intent.

## Verdict (draft)

The grant design is sound and this extends rather than dilutes it: fleet reach
attaches to `td`-*created* membership (attested in a hook-locked registry, not a
forgeable label), authorized once as a refresh-style director grant that mints
short liveness-checked access, with a set-only user denylist that beats every
grant. Scope widens; freshness does not. Ready for user review; no build until
the review fork is resolved.
