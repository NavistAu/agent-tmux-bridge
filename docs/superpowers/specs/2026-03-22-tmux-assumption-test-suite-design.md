# tmux Assumption Test Suite

## Problem

tcb sends keys to tmux panes and reads pane content. The code that does this is built on assumptions about how these operations behave — assumptions that are frequently wrong. For example:

- Sending `send-keys -l` to a pane with zsh in vi normal mode: the escape byte is consumed by ZLE, the remaining characters are interpreted as vi commands, and the text never arrives.
- Reading a pane with powerlevel10k: the scrollback changes between reads even though nothing was typed, because p10k rewrites prompt lines.

These aren't edge cases — they're common real-world configurations. The current code's approaches (pipe-pane markers, shell integration functions, content stabilization detection) are all downstream of these primitives, and they break when the primitives don't behave as expected.

We need a test suite that systematically maps how `send-keys` and pane reading actually behave across different environments, so we have ground truth to build on.

## Purpose

The test suite produces a **design reference for tcb**. The output is not test results to pass or fail against — it is the specification that tcb's architecture is built on.

When making design decisions about tcb — how to send delimiters, how to detect command boundaries, how to read output reliably — the results of this suite are the authoritative source. For example:

- **Delimiter strategy:** The suite tells us which characters and sequences survive `send-keys -l` intact across all environments, which ones survive in some but not others, and which ones are visible in `capture-pane` vs `pipe-pane` output. This directly determines what tcb can use as start/end markers.
- **Environment-specific handling:** The suite tells us where behavior is universal (safe to rely on without detection) vs where it diverges (requires tcb to detect the environment and adapt).
- **Read strategy:** The suite tells us whether `capture-pane` content is stable between reads, which environments rewrite scrollback, and what data `pipe-pane` provides that `capture-pane` doesn't — informing whether tcb should use one, the other, or both.

The matrix and discovery reports should be structured so that a developer (or an LLM) can look up: "I need to send an invisible marker to a pane — what are my options?" and get a concrete, tested answer.

## Approach

**Layered: Shell Probes + Rust Assertions**

1. **Probe layer (shell):** Docker-based test environments, shell script probes that exercise send-keys / capture-pane / pipe-pane, structured JSON output recording what actually happened. Produces the design reference documents.
2. **Assertion layer (Rust):** Integration tests that assert on behaviors we've promoted to guarantees — things tcb's code relies on that must not regress. Lives alongside existing `tests/integration/` tests. Comes later, after the probe layer has mapped the territory.

The probe layer is the priority. It produces the ground truth that tcb's design and implementation decisions are based on.

## Environment Matrix

Each environment is a Docker image with tmux and a specific shell/program configuration. All images share a common base.

| Image | What's Running | Key Config | Why |
|-------|---------------|------------|-----|
| `tcb-test-bash` | bash 5.x | Vanilla, no readline customization | Simplest baseline |
| `tcb-test-zsh-vanilla` | zsh | No frameworks, emacs mode | Zsh defaults |
| `tcb-test-zsh-vi` | zsh | `bindkey -v` (vi mode) | Escape byte consumed by ZLE |
| `tcb-test-zsh-p10k` | zsh + powerlevel10k | Transient prompt, instant prompt | Scrollback rewriting, prompt redraw |
| `tcb-test-zsh-omz` | zsh + oh-my-zsh | Popular theme + plugins | Common real-world config |
| `tcb-test-fish` | fish | Vanilla | Different shell paradigm |
| `tcb-test-vim` | vim (inside bash) | Normal mode by default | Modal editor, non-shell |
| `tcb-test-python-repl` | python3 REPL | Vanilla | Interactive non-shell program |
| `tcb-test-node-repl` | node REPL | Vanilla | Interactive non-shell program |
| `tcb-test-running-proc` | bash running `cat` or `sleep` | Mid-process, no prompt | No line editor active |
| `tcb-test-tmux-tpm` | bash | tmux with tpm + popular plugins | tmux plugin ecosystem |
| `tcb-test-user-shell` | User's shell | Mounts `$HOME` for real shell config | Real-world validation |
| `tcb-test-user-tmux` | User's shell | Mounts `$HOME` for real tmux config | Real-world tmux config |

The base image version-matches tmux to the host system and installs: tmux, coreutils, the probe harness script.

## Probe Design

Each probe is a self-contained shell script that runs inside a Docker container against a tmux session. Every probe follows the same pattern:

1. Set up the pane in a known state (see Setup below)
2. Read the pane (capture-pane before)
3. Perform an action (send-keys, or just wait)
4. Read the pane again (capture-pane after)
5. Compute diff and compare against expected diff
6. Record structured output: what was sent, what changed, hex dumps of raw bytes

### Setup and stabilization

**Setting up known state:** Probes that need a specific pane state (e.g. vi normal mode, completion menu open, partial input on line) achieve it by sending key sequences to the pane and then verifying via capture-pane that the expected state was reached before proceeding. If the setup cannot be verified, the probe records a setup failure rather than producing misleading results. Some setups are environment-specific — a completion menu probe may not be meaningful in every environment, and that's a valid recorded outcome.

**Stabilization timing:** After sending keys, probes use the harness `wait_stable` function, which polls capture-pane until two consecutive captures (50ms apart) produce identical content, with a configurable timeout (default 2s). This avoids both fixed sleeps (too slow or too fast) and racing the terminal.

### Harness

All probes source `harness.sh`, which provides:

- `capture_pane [pane_id]` — runs `tmux capture-pane -p -t $pane_id`, returns content
- `capture_pane_escapes [pane_id]` — runs with `-e` flag, returns content with escapes
- `capture_hex [pane_id]` — captures and returns hex-encoded content
- `send_keys [pane_id] [text]` — runs `tmux send-keys -t $pane_id -l "$text"`
- `send_keys_raw [pane_id] [keys]` — runs `tmux send-keys -t $pane_id $keys` (no `-l`)
- `wait_stable [pane_id] [timeout_ms]` — polls until content stabilizes
- `compute_diff [before] [after]` — produces a unified diff of two captures
- `get_tmux_options [pane_id]` — collects relevant tmux option values
- `emit_result` — takes fields as arguments, writes the JSON record to stdout
- `hex_encode [text]` — returns hex representation of input
- `setup_failed [reason]` — emits a result record with setup_failure status

### Expected diffs and the observation-first workflow

On first run, probes have no expected diffs — they are in observation mode, recording what actually happens. The first run's output is reviewed by a human, and observed diffs that represent understood behavior are committed as the expected baselines. Subsequent runs compare against these baselines. This means we never bake in assumptions before verifying them — the ground truth comes first.

### Probe catalog

```
probe/
  send-keys/
    01-literal-text.sh           # Send plain ASCII "hello world"
    02-special-characters.sh     # Quotes, backslashes, semicolons, pipes, $, !, etc.
    03-escape-sequences.sh       # \x1b-prefixed sequences (CSI, OSC)
    04-newline.sh                # Send text followed by Enter
    05-multiline.sh              # Send multiple lines at once
    06-unicode.sh                # Emoji, CJK, combining characters
    07-nonprinting.sh            # Zero-width, PUA, control characters
    08-long-text.sh              # Text longer than terminal width
    09-rapid-fire.sh             # Multiple send-keys in quick succession
    10-to-partial-input.sh       # Send when there's already text on the line
    11-to-completion-menu.sh     # Send when a completion menu is open
    12-to-search-mode.sh         # Send when shell is in reverse-i-search or similar
    13-to-heredoc-prompt.sh      # Send when shell is waiting for heredoc/continuation
    14-to-raw-mode-process.sh    # Send when a raw-mode program has stdin
  capture-pane/
    01-idle-prompt.sh            # Capture at idle prompt
    02-after-command.sh          # Capture after running `echo hello`
    03-scrollback-stability.sh   # Capture twice with no input, diff them
    04-scrollback-vs-visible.sh  # Compare -S scrollback range vs visible region
    05-escape-modes.sh           # Compare -p vs -e vs default
    06-long-output.sh            # Capture after command with 1000+ lines
    07-mid-command.sh            # Capture while a command is still running
    08-after-clear.sh            # Capture after `clear` or Ctrl-L
    09-after-resize.sh           # Capture after terminal resize
    10-content-stabilization.sh  # How long until content stops changing after a command
    11-prompt-detection.sh       # Where is the prompt in the capture output
    12-ansi-sequence-coverage.sh # What sequences appear in -e that -p strips
  pipe-pane/
    01-idle.sh                   # Start pipe-pane on idle prompt, record what arrives
    02-command-output.sh         # Run a command, compare pipe-pane vs capture-pane
    03-escape-content.sh         # What escape sequences appear in pipe-pane output
    04-start-stop-side-effects.sh # Does starting/stopping pipe-pane alter pane state
    05-timing.sh                 # Timestamps on pipe-pane data vs command lifecycle
    06-input-vs-output.sh        # Does pipe-pane capture send-keys input or only output
  tmux-config/
    01-escape-time.sh            # send-keys behavior at escape-time 0 vs 500
    02-allow-passthrough.sh      # Effect on escape sequence handling
    03-default-terminal.sh       # Capture differences between TERM values
    04-set-clipboard.sh          # OSC 52 behavior
```

tmux-config probes test tmux server/session settings, not shell behavior. They run against `tcb-test-bash` only (the simplest baseline) to isolate the tmux variable. If a tmux setting interacts with a specific shell feature (e.g. escape-time + vi mode), a dedicated probe in `send-keys/` covers that combination against the relevant environment.

```
```

### Probe output format

Every probe emits a JSON record to stdout:

```json
{
  "probe": "send-keys/03-escape-sequences",
  "environment": "zsh-vi",
  "description": "Send CSI color sequence via send-keys -l",
  "setup": "pane at idle zsh prompt, vi mode, normal mode",
  "action": "tmux send-keys -l '\\x1b[31mred\\x1b[0m'",
  "capture_before": "% ",
  "capture_after": "% llo world",
  "capture_before_hex": "2520",
  "capture_after_hex": "25206c6c6f20776f726c64",
  "diff": "- % \n+ % llo world",
  "expected_diff": "- % \n+ % \\x1b[31mred\\x1b[0m",
  "assumption_holds": false,
  "pipe_pane_output": null,
  "pipe_pane_output_hex": null,
  "pane_current_command": "zsh",
  "tmux_options": {
    "escape-time": "500",
    "allow-passthrough": "off",
    "default-terminal": "screen-256color"
  },
  "notes": "escape byte consumed by vi-cmd-mode, remaining chars interpreted as vi commands"
}
```

Key fields:

- **`diff`** and **`expected_diff`**: The expected diff encodes our assumption. When `diff` doesn't match `expected_diff`, the assumption is wrong and `assumption_holds` is false.
- **`*_hex`**: Raw hex alongside text so we can see exactly what bytes are present without display ambiguity.
- **`tmux_options`**: Relevant tmux settings at the time of the probe, so we can correlate behavior with config.
- **`notes`**: Human-readable observation filled in by the probe when it detects known patterns.

## Orchestrator

A shell script (`run-probes.sh`) drives the full test run.

### Responsibilities

1. **Build Docker images** — only when Dockerfiles or configs change
2. **Run probes** — for each (environment, probe) pair, start a container, execute the probe, collect JSON from stdout
3. **Aggregate** — `jq` merges probe outputs into `matrix.json`
4. **Generate reports** — `generate-report.sh` reads `matrix.json` and produces markdown
5. **Handle probe failures** — if a probe exits non-zero, produces no output, or emits malformed JSON, the orchestrator records an error entry (`"status": "error"`) with stderr captured, and continues to the next probe

### Usage

```bash
# Run everything
./run-probes.sh

# Filter by environment
./run-probes.sh --env zsh-vi

# Filter by probe
./run-probes.sh --probe send-keys/03*

# Run in parallel (container-level parallelism)
./run-probes.sh --parallel 4

# Run with user's home directory mounted
./run-probes.sh --env user-shell --mount-home
```

### Report output

```
results/
  raw/
    2026-03-22T14:30:00/
      zsh-vi/
        send-keys-01-literal-text.json
        send-keys-03-escape-sequences.json
        ...
      bash/
        ...
  matrix.json             # Full aggregated data
  matrix.md               # Assumption × environment grid
  discoveries.md          # Only broken assumptions with detail and hex dumps
  diff-from-last.md       # What changed since previous run
```

### matrix.md format

A grid showing which assumptions hold in which environments:

```
| Probe | bash | zsh | zsh-vi | zsh-p10k | fish | vim | python | node | proc |
|-------|------|-----|--------|----------|------|-----|--------|------|------|
| send-keys/01-literal-text | ✓ | ✓ | ✓ | ✓ | ✓ | ✗ | ✓ | ✓ | ✓ |
| send-keys/03-escape-seq | ✓ | ✓ | ✗ | ✓ | ✓ | ✗ | ✓ | ✓ | ✓ |
| capture/03-scrollback | ✓ | ✓ | ✓ | ✗ | ✓ | ✓ | ✓ | ✓ | ✓ |
| ... |
```

The `discoveries.md` is the most valuable artifact — every ✗ in the matrix gets a full entry with hex dumps, diffs, and explanation of what assumption broke and how.

## Rust Assertion Layer

After the probe layer has mapped the territory:

1. Review `discoveries.md` and the full matrix
2. For behaviors we want to guarantee (or explicitly handle), promote them to Rust integration tests
3. These tests live in `src/cli/crates/tcb/tests/integration/test_tmux_assumptions.rs`
4. They read from `matrix.json` or re-run specific probes and assert on expected results
5. They run as part of `cargo test` alongside existing integration tests

This layer is not built yet. It comes after we have ground truth data from the probe layer.

## Directory Structure

```
tests/
  tmux-assumptions/
    Dockerfile.base                  # Common base: tmux, coreutils, probe harness
    Dockerfile.bash                  # bash environment
    Dockerfile.zsh-vanilla           # zsh vanilla
    Dockerfile.zsh-vi                # zsh vi mode
    Dockerfile.zsh-p10k              # zsh + powerlevel10k
    Dockerfile.zsh-omz               # zsh + oh-my-zsh
    Dockerfile.fish                  # fish
    Dockerfile.vim                   # vim
    Dockerfile.python-repl           # python3
    Dockerfile.node-repl             # node
    Dockerfile.running-proc          # cat/sleep
    Dockerfile.tmux-tpm              # tmux with tpm plugins
    # user-shell and user-tmux use Dockerfile.base with $HOME mounted at runtime
    # via run-probes.sh --mount-home, no separate Dockerfiles needed
    probe/
      harness.sh                     # Common functions: capture, diff, emit JSON
      send-keys/
        01-literal-text.sh
        ...
      capture-pane/
        01-idle-prompt.sh
        ...
      pipe-pane/
        01-idle.sh
        ...
      tmux-config/
        01-escape-time.sh
        ...
    run-probes.sh                    # Orchestrator
    generate-report.sh               # Report generator
    results/                         # Output directory (gitignored)
```

## What This Gives Us

1. **Design reference** — when building or modifying tcb features (delimiter markers, output extraction, command detection), the suite results are the spec. Design decisions cite specific probe results, not assumptions.
2. **Reviewable coverage** — anyone can read the probe list and ask "are we missing a case?" and add it
3. **Regression detection** — re-run after tmux upgrades, shell updates, or config changes and see if the ground rules changed
4. **Bug report tooling** — users mount their `$HOME` and run the suite, send us the results, and we can see exactly where their environment diverges
5. **Design questions the suite answers:**
   - What bytes/sequences can I send to any pane and expect them to arrive intact?
   - What bytes/sequences survive in `capture-pane` output? In `pipe-pane` output?
   - Can I use non-printing characters as invisible delimiters? Which ones, in which environments?
   - Is `capture-pane` content stable between reads? Where isn't it?
   - How long does content take to stabilize after a command?
   - Where does `pane_current_command` work for completion detection, and where doesn't it?
