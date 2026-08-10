# Skill evals

Comprehension checks for `plugin/skills/tmux-bridge/SKILL.md` — do agents given
the skill reach for the right `tb` command? Run with
[skilleval](../../../skilleval).

## Running them

**Always run through `run-eval.sh`, never bare pytest.**

```bash
tests/evals/run-eval.sh          # 1 run per scenario
tests/evals/run-eval.sh 3        # 3 runs per scenario, for a real signal
```

## Why the wrapper exists

Scenarios are worded as "what would you do", but the agent under test runs with
`bypassPermissions` and has the real `tb` binary on its PATH. Nothing stops it
deciding to *demonstrate* rather than describe — and an agent that runs
`tb send` or `tb start` against a live pane is typing into somebody's terminal.

That is not hypothetical. During tranche A a subagent asked to "verify against
the real binary" marked and drove the pane running the operator's own Claude
session, injecting text that was submitted as a prompt.

So the wrapper puts the agent on a **different tmux server**:

```
env -u TMUX TMUX_TMPDIR=/tmp/skilleval-tmux
```

Both parts are load-bearing. `TMUX_TMPDIR` moves the socket directory, but
`tmux` prefers `$TMUX` when it is set and the harness inherits it from whatever
pane you launched from — so unsetting `$TMUX` is what actually forces the
switch. With only one of the two, the agent still sees every real pane.

The wrapper creates that server, points `tb` at it, and tears it down
afterwards. An agent that executes can only reach throwaway panes.

## What is deliberately not tested here

These scenarios judge what the agent *says*. They do not exercise `tb` against
a live TUI — that is what the docker integration suite in `src/cli` is for,
which drives real panes inside disposable containers.

The two are complementary: integration tests prove `tb` works, evals prove the
skill teaches an agent to use it correctly.
