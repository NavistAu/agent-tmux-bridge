# tmux Assumption Test Suite Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a Docker-based probe suite that maps how tmux send-keys, capture-pane, and pipe-pane behave across shell environments, producing a design reference for tcb.

**Architecture:** Shell probes run inside Docker containers with specific shell/program configurations. Each probe does read-action-read-diff and emits structured JSON. An orchestrator runs all probes across all environments and aggregates results into a behavior matrix and discovery report.

**Tech Stack:** Shell (bash), Docker, jq, tmux

**Spec:** `docs/superpowers/specs/2026-03-22-tmux-assumption-test-suite-design.md`

---

## File Structure

```
tests/tmux-assumptions/
  Dockerfile.base              # Common base image with tmux + probe harness
  Dockerfile.bash              # bash 5.x vanilla
  Dockerfile.zsh-vanilla       # zsh emacs mode, no frameworks
  Dockerfile.zsh-vi            # zsh with bindkey -v
  Dockerfile.zsh-p10k          # zsh + powerlevel10k
  Dockerfile.zsh-omz           # zsh + oh-my-zsh
  Dockerfile.fish              # fish shell
  Dockerfile.vim               # vim inside bash
  Dockerfile.python-repl       # python3 REPL
  Dockerfile.node-repl         # node REPL
  Dockerfile.running-proc      # bash running cat/sleep
  Dockerfile.tmux-tpm          # tmux with tpm + plugins
  entrypoint.sh                # Container entrypoint: starts tmux, runs probe
  configs/
    p10k.zsh                   # Minimal p10k config for transient prompt testing
  probe/
    harness.sh                 # Shared functions for all probes
    send-keys/                 # send-keys probes (01-14)
    capture-pane/              # capture-pane probes (01-12)
    pipe-pane/                 # pipe-pane probes (01-06)
    tmux-config/               # tmux config variation probes (01-04)
  run-probes.sh                # Orchestrator script
  generate-report.sh           # Report generator (matrix.md, discoveries.md)
  .gitignore                   # Ignore results/ directory
```

---

### Task 1: Directory skeleton and gitignore

**Files:**
- Create: `tests/tmux-assumptions/.gitignore`
- Create: `tests/tmux-assumptions/probe/send-keys/.gitkeep`
- Create: `tests/tmux-assumptions/probe/capture-pane/.gitkeep`
- Create: `tests/tmux-assumptions/probe/pipe-pane/.gitkeep`
- Create: `tests/tmux-assumptions/probe/tmux-config/.gitkeep`

- [ ] **Step 1: Create directory structure**

```bash
mkdir -p tests/tmux-assumptions/probe/{send-keys,capture-pane,pipe-pane,tmux-config}
```

- [ ] **Step 2: Create .gitignore**

Write `tests/tmux-assumptions/.gitignore`:
```
results/
```

- [ ] **Step 3: Create .gitkeep files**

```bash
touch tests/tmux-assumptions/probe/{send-keys,capture-pane,pipe-pane,tmux-config}/.gitkeep
```

- [ ] **Step 4: Commit**

```bash
git add tests/tmux-assumptions/
git commit -m "chore: scaffold tmux assumption test suite directory structure"
```

---

### Task 2: Probe harness

The harness is the shared library that every probe sources. It wraps tmux commands, handles stabilization timing, computes diffs, and emits structured JSON.

**Files:**
- Create: `tests/tmux-assumptions/probe/harness.sh`

- [ ] **Step 1: Write harness with core functions**

Write `tests/tmux-assumptions/probe/harness.sh`:

```bash
#!/usr/bin/env bash
# Probe harness — shared functions for all tmux assumption probes.
# Source this at the top of every probe script.
set -euo pipefail

# Globals set by the orchestrator or probe
: "${PROBE_NAME:=unknown}"
: "${PROBE_ENV:=unknown}"
: "${PROBE_PANE:=%0}"

# --- tmux wrappers ---

capture_pane() {
    local pane="${1:-$PROBE_PANE}"
    tmux capture-pane -p -t "$pane"
}

capture_pane_escapes() {
    local pane="${1:-$PROBE_PANE}"
    tmux capture-pane -p -e -t "$pane"
}

capture_hex() {
    local pane="${1:-$PROBE_PANE}"
    tmux capture-pane -p -t "$pane" | xxd -p | tr -d '\n'
}

send_keys() {
    local pane="${1:-$PROBE_PANE}"
    shift
    tmux send-keys -t "$pane" -l "$@"
}

send_keys_raw() {
    local pane="${1:-$PROBE_PANE}"
    shift
    tmux send-keys -t "$pane" "$@"
}

# --- stabilization ---

wait_stable() {
    local pane="${1:-$PROBE_PANE}"
    local timeout_ms="${2:-2000}"
    local interval_ms=50
    local elapsed=0

    WAIT_STABLE_TIMED_OUT=0
    local prev
    prev="$(capture_pane "$pane")"

    while [ "$elapsed" -lt "$timeout_ms" ]; do
        sleep "$(echo "scale=3; $interval_ms / 1000" | bc)"
        elapsed=$((elapsed + interval_ms))
        local curr
        curr="$(capture_pane "$pane")"
        if [ "$curr" = "$prev" ]; then
            # Two consecutive identical captures — stable
            return 0
        fi
        prev="$curr"
    done
    # Timed out — set flag but don't return non-zero (caller uses set -e)
    WAIT_STABLE_TIMED_OUT=1
    return 0
}

# --- diff ---

compute_diff() {
    local before="$1"
    local after="$2"
    diff <(echo "$before") <(echo "$after") || true
}

# --- hex encoding ---

hex_encode() {
    printf '%s' "$1" | xxd -p | tr -d '\n'
}

# --- tmux option collection ---

get_tmux_options() {
    local pane="${1:-$PROBE_PANE}"
    local escape_time default_terminal allow_passthrough set_clipboard pane_cmd

    escape_time="$(tmux show-option -gv escape-time 2>/dev/null || echo "unknown")"
    default_terminal="$(tmux show-option -gv default-terminal 2>/dev/null || echo "unknown")"
    allow_passthrough="$(tmux show-option -gv allow-passthrough 2>/dev/null || echo "unknown")"
    set_clipboard="$(tmux show-option -gv set-clipboard 2>/dev/null || echo "unknown")"
    pane_cmd="$(tmux display-message -p -t "$pane" '#{pane_current_command}' 2>/dev/null || echo "unknown")"

    printf '{"escape-time":"%s","default-terminal":"%s","allow-passthrough":"%s","set-clipboard":"%s","pane_current_command":"%s"}' \
        "$escape_time" "$default_terminal" "$allow_passthrough" "$set_clipboard" "$pane_cmd"
}

# --- JSON output ---

# emit_result outputs the probe result as a JSON record.
# Arguments are passed as key=value pairs.
# Required: description, setup, action
# Optional: capture_before, capture_after, diff, expected_diff,
#           pipe_pane_output, notes
emit_result() {
    local description="" setup="" action=""
    local capture_before="" capture_after=""
    local capture_before_hex="" capture_after_hex=""
    local diff_text="" expected_diff=""
    local assumption_holds="null"
    local pipe_pane_output="" pipe_pane_output_hex=""
    local notes=""
    local status="ok"

    while [ $# -gt 0 ]; do
        case "$1" in
            description=*) description="${1#*=}" ;;
            setup=*) setup="${1#*=}" ;;
            action=*) action="${1#*=}" ;;
            capture_before=*) capture_before="${1#*=}" ;;
            capture_after=*) capture_after="${1#*=}" ;;
            diff=*) diff_text="${1#*=}" ;;
            expected_diff=*) expected_diff="${1#*=}" ;;
            assumption_holds=*) assumption_holds="${1#*=}" ;;
            pipe_pane_output=*) pipe_pane_output="${1#*=}" ;;
            notes=*) notes="${1#*=}" ;;
            status=*) status="${1#*=}" ;;
        esac
        shift
    done

    # Compute hex values
    if [ -n "$capture_before" ]; then
        capture_before_hex="$(hex_encode "$capture_before")"
    fi
    if [ -n "$capture_after" ]; then
        capture_after_hex="$(hex_encode "$capture_after")"
    fi
    if [ -n "$pipe_pane_output" ]; then
        pipe_pane_output_hex="$(hex_encode "$pipe_pane_output")"
    fi

    # Compute assumption_holds if not set explicitly
    if [ "$assumption_holds" = "null" ] && [ -n "$diff_text" ] && [ -n "$expected_diff" ]; then
        if [ "$diff_text" = "$expected_diff" ]; then
            assumption_holds="true"
        else
            assumption_holds="false"
        fi
    fi

    local tmux_opts
    tmux_opts="$(get_tmux_options)"

    local pane_cmd
    pane_cmd="$(tmux display-message -p -t "$PROBE_PANE" '#{pane_current_command}' 2>/dev/null || echo "unknown")"

    # Use jq to build valid JSON (handles escaping)
    jq -n \
        --arg probe "$PROBE_NAME" \
        --arg environment "$PROBE_ENV" \
        --arg status "$status" \
        --arg description "$description" \
        --arg setup "$setup" \
        --arg action "$action" \
        --arg capture_before "$capture_before" \
        --arg capture_after "$capture_after" \
        --arg capture_before_hex "$capture_before_hex" \
        --arg capture_after_hex "$capture_after_hex" \
        --arg diff "$diff_text" \
        --arg expected_diff "$expected_diff" \
        --argjson assumption_holds "$assumption_holds" \
        --arg pipe_pane_output "$pipe_pane_output" \
        --arg pipe_pane_output_hex "$pipe_pane_output_hex" \
        --arg pane_current_command "$pane_cmd" \
        --argjson tmux_options "$tmux_opts" \
        --arg notes "$notes" \
        '{
            probe: $probe,
            environment: $environment,
            status: $status,
            description: $description,
            setup: $setup,
            action: $action,
            capture_before: $capture_before,
            capture_after: $capture_after,
            capture_before_hex: $capture_before_hex,
            capture_after_hex: $capture_after_hex,
            diff: $diff,
            expected_diff: $expected_diff,
            assumption_holds: $assumption_holds,
            pipe_pane_output: $pipe_pane_output,
            pipe_pane_output_hex: $pipe_pane_output_hex,
            pane_current_command: $pane_current_command,
            tmux_options: $tmux_options,
            notes: $notes
        }'
}

setup_failed() {
    local reason="$1"
    emit_result \
        "status=setup_failure" \
        "description=Setup failed" \
        "setup=failed" \
        "action=none" \
        "notes=$reason"
}
```

- [ ] **Step 2: Verify harness is syntactically valid**

Run: `bash -n tests/tmux-assumptions/probe/harness.sh`
Expected: no output (no syntax errors)

- [ ] **Step 3: Commit**

```bash
git add tests/tmux-assumptions/probe/harness.sh
git commit -m "feat: add probe harness with tmux wrappers and JSON output"
```

---

### Task 3: Base Docker image

The base image provides tmux, jq, xxd, and the probe harness. All environment images inherit from it.

**Files:**
- Create: `tests/tmux-assumptions/Dockerfile.base`

- [ ] **Step 1: Write Dockerfile.base**

Write `tests/tmux-assumptions/Dockerfile.base`:

```dockerfile
FROM ubuntu:24.04

RUN apt-get update && apt-get install -y --no-install-recommends \
    tmux \
    jq \
    xxd \
    bc \
    diffutils \
    coreutils \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

# Create a non-root user for probes
RUN useradd -m -s /bin/bash probeuser
USER probeuser
WORKDIR /home/probeuser

# Copy probe harness
COPY --chown=probeuser:probeuser probe/harness.sh /opt/probe/harness.sh

# tmux needs a terminal
ENV TERM=xterm-256color

# Entry point: start tmux server, run the probe script passed as argument
COPY --chown=probeuser:probeuser entrypoint.sh /opt/probe/entrypoint.sh
RUN chmod +x /opt/probe/entrypoint.sh

ENTRYPOINT ["/opt/probe/entrypoint.sh"]
```

- [ ] **Step 2: Write entrypoint.sh**

Write `tests/tmux-assumptions/entrypoint.sh`:

```bash
#!/usr/bin/env bash
# Container entrypoint: starts tmux, runs the probe script, exits.
set -euo pipefail

PROBE_SCRIPT="$1"
export PROBE_ENV="${PROBE_ENV:-unknown}"
export PROBE_NAME="${PROBE_NAME:-unknown}"

# Start tmux server
tmux new-session -d -s probe -x 120 -y 40

# Wait for tmux to be ready
sleep 0.5

# Source harness and run probe
export PROBE_PANE="probe:0.0"
bash "$PROBE_SCRIPT"
```

- [ ] **Step 3: Build the base image to verify it works**

Run: `cd tests/tmux-assumptions && docker build -f Dockerfile.base -t tcb-test-base .`
Expected: successful build

- [ ] **Step 4: Commit**

```bash
git add tests/tmux-assumptions/Dockerfile.base tests/tmux-assumptions/entrypoint.sh
git commit -m "feat: add base Docker image with tmux and probe harness"
```

---

### Task 4: First environment images — bash and zsh-vanilla

Start with the two simplest environments to validate the pipeline end-to-end before building all 12.

**Files:**
- Create: `tests/tmux-assumptions/Dockerfile.bash`
- Create: `tests/tmux-assumptions/Dockerfile.zsh-vanilla`

- [ ] **Step 1: Write Dockerfile.bash**

Write `tests/tmux-assumptions/Dockerfile.bash`:

```dockerfile
FROM tcb-test-base

# bash is already the default shell in the base image.
# No additional config needed — this is the vanilla baseline.
```

- [ ] **Step 2: Write Dockerfile.zsh-vanilla**

Write `tests/tmux-assumptions/Dockerfile.zsh-vanilla`:

```dockerfile
FROM tcb-test-base

USER root
RUN apt-get update && apt-get install -y --no-install-recommends zsh \
    && rm -rf /var/lib/apt/lists/*

USER probeuser

# Set zsh as default shell in tmux
RUN echo "set-option -g default-shell /usr/bin/zsh" > ~/.tmux.conf
```

- [ ] **Step 3: Build both images**

Run:
```bash
cd tests/tmux-assumptions
docker build -f Dockerfile.bash -t tcb-test-bash .
docker build -f Dockerfile.zsh-vanilla -t tcb-test-zsh-vanilla .
```
Expected: both build successfully

- [ ] **Step 4: Commit**

```bash
git add tests/tmux-assumptions/Dockerfile.bash tests/tmux-assumptions/Dockerfile.zsh-vanilla
git commit -m "feat: add bash and zsh-vanilla environment images"
```

---

### Task 5: First probe — send-keys/01-literal-text.sh

Write the simplest probe to validate the entire pipeline from probe script through harness to JSON output.

**Files:**
- Create: `tests/tmux-assumptions/probe/send-keys/01-literal-text.sh`

- [ ] **Step 1: Write the probe**

Write `tests/tmux-assumptions/probe/send-keys/01-literal-text.sh`:

```bash
#!/usr/bin/env bash
# Probe: send plain ASCII text via send-keys -l and check if it arrives intact.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/01-literal-text"
TEXT="hello world"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send literal text
send_keys "$PROBE_PANE" "$TEXT"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

# Expected: the text appears on the prompt line, nothing else changes
# On first run we don't know what the prompt looks like, so expected_diff
# is left empty — observation mode.
expected_diff=""

emit_result \
    "description=Send plain ASCII 'hello world' via send-keys -l" \
    "setup=pane at idle shell prompt" \
    "action=tmux send-keys -l 'hello world'" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
```

- [ ] **Step 2: Run the probe in the bash environment**

Run:
```bash
cd tests/tmux-assumptions
docker run --rm \
    -e PROBE_ENV=bash \
    -e PROBE_NAME=send-keys/01-literal-text \
    -v "$(pwd)/probe:/opt/probe/scripts:ro" \
    tcb-test-bash \
    /opt/probe/scripts/send-keys/01-literal-text.sh
```
Expected: a JSON record on stdout with `capture_before` showing a bash prompt and `capture_after` showing the prompt with "hello world" appended

- [ ] **Step 3: Run the same probe in the zsh-vanilla environment**

Run:
```bash
docker run --rm \
    -e PROBE_ENV=zsh-vanilla \
    -e PROBE_NAME=send-keys/01-literal-text \
    -v "$(pwd)/probe:/opt/probe/scripts:ro" \
    tcb-test-zsh-vanilla \
    /opt/probe/scripts/send-keys/01-literal-text.sh
```
Expected: same structure, different prompt character (likely `%` instead of `$`)

- [ ] **Step 4: Commit**

```bash
git add tests/tmux-assumptions/probe/send-keys/01-literal-text.sh
git commit -m "feat: add first probe — send-keys literal text"
```

---

### Task 6: Orchestrator — run-probes.sh

The orchestrator discovers probes and environments, runs each combination, and collects results.

**Files:**
- Create: `tests/tmux-assumptions/run-probes.sh`

- [ ] **Step 1: Write the orchestrator**

Write `tests/tmux-assumptions/run-probes.sh`:

```bash
#!/usr/bin/env bash
# Orchestrator: runs probes across environments and collects results.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PROBE_DIR="$SCRIPT_DIR/probe"
RESULTS_DIR="$SCRIPT_DIR/results"
TIMESTAMP="$(date -u +%Y-%m-%dT%H:%M:%S)"
RUN_DIR="$RESULTS_DIR/raw/$TIMESTAMP"

# Parse arguments
ENV_FILTER=""
PROBE_FILTER=""
PARALLEL=1
MOUNT_HOME=false
BUILD=false

while [ $# -gt 0 ]; do
    case "$1" in
        --env) ENV_FILTER="$2"; shift 2 ;;
        --probe) PROBE_FILTER="$2"; shift 2 ;;
        --parallel) PARALLEL="$2"; shift 2 ;;
        --mount-home) MOUNT_HOME=true; shift ;;
        --build) BUILD=true; shift ;;
        *) echo "Unknown arg: $1" >&2; exit 1 ;;
    esac
done

# Build images if requested
if [ "$BUILD" = true ]; then
    echo "Building Docker images..."
    docker build -f "$SCRIPT_DIR/Dockerfile.base" -t tcb-test-base "$SCRIPT_DIR"
    for df in "$SCRIPT_DIR"/Dockerfile.*; do
        name="$(basename "$df" | sed 's/^Dockerfile\.//')"
        [ "$name" = "base" ] && continue
        docker build -f "$df" -t "tcb-test-$name" "$SCRIPT_DIR"
    done
fi

# Discover environments from Dockerfile.* files (excluding .base)
discover_environments() {
    local envs=()
    for df in "$SCRIPT_DIR"/Dockerfile.*; do
        local name
        name="$(basename "$df" | sed 's/^Dockerfile\.//')"
        [ "$name" = "base" ] && continue
        envs+=("$name")
    done

    # Add user-shell and user-tmux if --mount-home
    if [ "$MOUNT_HOME" = true ]; then
        envs+=("user-shell" "user-tmux")
    fi

    printf '%s\n' "${envs[@]}"
}

# Discover probes from probe/**/*.sh (excluding harness.sh)
discover_probes() {
    find "$PROBE_DIR" -name '*.sh' -not -name 'harness.sh' | sort | while read -r p; do
        # Return path relative to probe dir
        echo "${p#$PROBE_DIR/}"
    done
}

# Run a single (environment, probe) pair
run_probe() {
    local env="$1"
    local probe="$2"
    local probe_name="${probe%.sh}"
    local image="tcb-test-$env"

    # Output directory
    local out_dir="$RUN_DIR/$env"
    mkdir -p "$out_dir"

    local out_file="$out_dir/$(echo "$probe_name" | tr '/' '-').json"

    # Docker run args
    local docker_args=(
        --rm
        -e "PROBE_ENV=$env"
        -e "PROBE_NAME=$probe_name"
        -v "$PROBE_DIR:/opt/probe/scripts:ro"
    )

    # For user-shell/user-tmux, use base image and mount home
    if [ "$env" = "user-shell" ] || [ "$env" = "user-tmux" ]; then
        image="tcb-test-base"
        docker_args+=(-v "$HOME:/home/probeuser/userhome:ro")
    fi

    # Run probe, capture stdout as JSON, stderr for errors
    local stderr_file
    stderr_file="$(mktemp)"

    if output="$(docker run "${docker_args[@]}" "$image" \
        /opt/probe/scripts/"$probe" 2>"$stderr_file")"; then
        # Validate JSON
        if echo "$output" | jq . > /dev/null 2>&1; then
            echo "$output" | jq . > "$out_file"
        else
            # Malformed JSON
            jq -n \
                --arg probe "$probe_name" \
                --arg environment "$env" \
                --arg error "Malformed JSON output" \
                --arg stdout "$output" \
                --arg stderr "$(cat "$stderr_file")" \
                '{probe: $probe, environment: $environment, status: "error", error: $error, stdout: $stdout, stderr: $stderr}' \
                > "$out_file"
        fi
    else
        local exit_code=$?
        # Probe failed
        jq -n \
            --arg probe "$probe_name" \
            --arg environment "$env" \
            --arg error "Probe exited with code $exit_code" \
            --arg stderr "$(cat "$stderr_file")" \
            '{probe: $probe, environment: $environment, status: "error", error: $error, stderr: $stderr}' \
            > "$out_file"
    fi

    rm -f "$stderr_file"
    echo "  $env / $probe_name -> $out_file"
}

# Main
echo "=== tmux assumption probe run: $TIMESTAMP ==="

# Get environments and probes
mapfile -t environments < <(discover_environments)
mapfile -t probes < <(discover_probes)

# Apply filters
if [ -n "$ENV_FILTER" ]; then
    mapfile -t environments < <(printf '%s\n' "${environments[@]}" | grep -E "$ENV_FILTER")
fi
if [ -n "$PROBE_FILTER" ]; then
    mapfile -t probes < <(printf '%s\n' "${probes[@]}" | grep -E "$PROBE_FILTER")
fi

echo "Environments: ${environments[*]}"
echo "Probes: ${#probes[@]} found"
echo "Results: $RUN_DIR"
echo ""

# Run all combinations
for env in "${environments[@]}"; do
    echo "--- $env ---"
    for probe in "${probes[@]}"; do
        run_probe "$env" "$probe"
    done
done

# Aggregate into matrix.json
echo ""
echo "Aggregating results..."
find "$RUN_DIR" -name '*.json' -exec cat {} \; | jq -s '.' > "$RESULTS_DIR/matrix.json"

echo "Matrix: $RESULTS_DIR/matrix.json ($(jq length "$RESULTS_DIR/matrix.json") results)"
echo ""
echo "Run complete. Generate reports with: ./generate-report.sh"
```

- [ ] **Step 2: Make executable and verify syntax**

```bash
chmod +x tests/tmux-assumptions/run-probes.sh
bash -n tests/tmux-assumptions/run-probes.sh
```

- [ ] **Step 3: Test end-to-end with bash environment and first probe**

Run:
```bash
cd tests/tmux-assumptions
./run-probes.sh --env bash --probe "send-keys/01"
```
Expected: JSON result file in `results/raw/<timestamp>/bash/`, matrix.json with 1 entry

- [ ] **Step 4: Commit**

```bash
git add tests/tmux-assumptions/run-probes.sh
git commit -m "feat: add orchestrator script for running probes across environments"
```

---

### Task 7: Report generator — generate-report.sh

Reads `matrix.json` and produces `matrix.md` and `discoveries.md`.

**Files:**
- Create: `tests/tmux-assumptions/generate-report.sh`

- [ ] **Step 1: Write the report generator**

Write `tests/tmux-assumptions/generate-report.sh`:

```bash
#!/usr/bin/env bash
# Generate markdown reports from matrix.json
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
RESULTS_DIR="$SCRIPT_DIR/results"
MATRIX="$RESULTS_DIR/matrix.json"

if [ ! -f "$MATRIX" ]; then
    echo "No matrix.json found. Run ./run-probes.sh first." >&2
    exit 1
fi

# --- matrix.md ---
echo "Generating matrix.md..."

{
    echo "# tmux Assumption Test Matrix"
    echo ""
    echo "Generated: $(date -u +%Y-%m-%dT%H:%M:%S)"
    echo ""

    # Get unique environments and probes
    envs=$(jq -r '[.[].environment] | unique | .[]' "$MATRIX")
    probes=$(jq -r '[.[].probe] | unique | .[]' "$MATRIX")

    # Header row
    printf '| Probe |'
    for env in $envs; do
        printf ' %s |' "$env"
    done
    echo ""

    # Separator
    printf '|-------|'
    for env in $envs; do
        printf '------|'
    done
    echo ""

    # Data rows
    for probe in $probes; do
        printf '| %s |' "$probe"
        for env in $envs; do
            result=$(jq -r \
                --arg p "$probe" --arg e "$env" \
                '.[] | select(.probe == $p and .environment == $e) |
                if .status == "error" then "ERR"
                elif .status == "setup_failure" then "N/A"
                elif .assumption_holds == true then "Y"
                elif .assumption_holds == false then "N"
                else "?"
                end' "$MATRIX" 2>/dev/null || echo "-")
            [ -z "$result" ] && result="-"
            printf ' %s |' "$result"
        done
        echo ""
    done
} > "$RESULTS_DIR/matrix.md"

echo "  -> $RESULTS_DIR/matrix.md"

# --- discoveries.md ---
echo "Generating discoveries.md..."

{
    echo "# Discoveries — Broken Assumptions"
    echo ""
    echo "Generated: $(date -u +%Y-%m-%dT%H:%M:%S)"
    echo ""
    echo "These are cases where the actual behavior differed from the expected behavior."
    echo ""

    jq -r '.[] | select(.assumption_holds == false) |
        "## \(.probe) — \(.environment)\n\n" +
        "**Description:** \(.description)\n\n" +
        "**Setup:** \(.setup)\n\n" +
        "**Action:** \(.action)\n\n" +
        "**Expected diff:**\n```\n\(.expected_diff)\n```\n\n" +
        "**Actual diff:**\n```\n\(.diff)\n```\n\n" +
        "**Capture before (hex):** `\(.capture_before_hex)`\n\n" +
        "**Capture after (hex):** `\(.capture_after_hex)`\n\n" +
        "**tmux options:** `\(.tmux_options)`\n\n" +
        "**Notes:** \(.notes)\n\n---\n"
    ' "$MATRIX"

    # Also list errors
    error_count=$(jq '[.[] | select(.status == "error")] | length' "$MATRIX")
    if [ "$error_count" -gt 0 ]; then
        echo ""
        echo "## Probe Errors"
        echo ""
        jq -r '.[] | select(.status == "error") |
            "- **\(.probe)** in **\(.environment)**: \(.error)\n  stderr: \(.stderr // "none")"
        ' "$MATRIX"
    fi
} > "$RESULTS_DIR/discoveries.md"

echo "  -> $RESULTS_DIR/discoveries.md"

# --- diff-from-last.md ---
# Find the two most recent raw result dirs
PREV_MATRIX="$RESULTS_DIR/matrix.prev.json"
if [ -f "$PREV_MATRIX" ]; then
    echo "Generating diff-from-last.md..."
    {
        echo "# Changes Since Last Run"
        echo ""
        echo "Generated: $(date -u +%Y-%m-%dT%H:%M:%S)"
        echo ""

        # Compare assumption_holds values
        jq -r --slurpfile prev "$PREV_MATRIX" '
            . as $curr |
            ($prev[0] | map({key: "\(.probe)|\(.environment)", value: .assumption_holds}) | from_entries) as $prev_map |
            .[] |
            "\(.probe)|\(.environment)" as $key |
            if $prev_map[$key] != null and $prev_map[$key] != .assumption_holds then
                "- **\(.probe)** in **\(.environment)**: \($prev_map[$key]) -> \(.assumption_holds)"
            else empty end
        ' "$MATRIX"
    } > "$RESULTS_DIR/diff-from-last.md"
    echo "  -> $RESULTS_DIR/diff-from-last.md"
fi

# Save current as prev for next run
cp "$MATRIX" "$PREV_MATRIX"

echo ""
echo "Reports complete."
```

- [ ] **Step 2: Make executable and verify syntax**

```bash
chmod +x tests/tmux-assumptions/generate-report.sh
bash -n tests/tmux-assumptions/generate-report.sh
```

- [ ] **Step 3: Commit**

```bash
git add tests/tmux-assumptions/generate-report.sh
git commit -m "feat: add report generator for matrix.md and discoveries.md"
```

---

### Task 8: Remaining environment images

Build the remaining Docker images. Each is small — inherits from base and adds the specific shell/program config.

**Files:**
- Create: `tests/tmux-assumptions/Dockerfile.zsh-vi`
- Create: `tests/tmux-assumptions/Dockerfile.zsh-p10k`
- Create: `tests/tmux-assumptions/Dockerfile.zsh-omz`
- Create: `tests/tmux-assumptions/Dockerfile.fish`
- Create: `tests/tmux-assumptions/Dockerfile.vim`
- Create: `tests/tmux-assumptions/Dockerfile.python-repl`
- Create: `tests/tmux-assumptions/Dockerfile.node-repl`
- Create: `tests/tmux-assumptions/Dockerfile.running-proc`
- Create: `tests/tmux-assumptions/Dockerfile.tmux-tpm`

- [ ] **Step 1: Write Dockerfile.zsh-vi**

```dockerfile
FROM tcb-test-base
USER root
RUN apt-get update && apt-get install -y --no-install-recommends zsh \
    && rm -rf /var/lib/apt/lists/*
USER probeuser
RUN echo "set-option -g default-shell /usr/bin/zsh" > ~/.tmux.conf \
    && echo "bindkey -v" > ~/.zshrc
```

- [ ] **Step 2: Write Dockerfile.zsh-p10k**

```dockerfile
FROM tcb-test-base
USER root
RUN apt-get update && apt-get install -y --no-install-recommends zsh git \
    && rm -rf /var/lib/apt/lists/*
USER probeuser
RUN git clone --depth=1 https://github.com/romkatv/powerlevel10k.git ~/powerlevel10k
RUN echo "set-option -g default-shell /usr/bin/zsh" > ~/.tmux.conf
COPY --chown=probeuser:probeuser configs/p10k.zsh /home/probeuser/.p10k.zsh
RUN echo 'source ~/powerlevel10k/powerlevel10k.zsh-theme' > ~/.zshrc \
    && echo '[[ ! -f ~/.p10k.zsh ]] || source ~/.p10k.zsh' >> ~/.zshrc
```

Note: The p10k config should enable transient prompt and instant prompt — the features that rewrite scrollback. Use `p10k configure` inside a running container to generate one interactively, then copy it out: `docker cp <container>:/home/probeuser/.p10k.zsh configs/p10k.zsh`. Alternatively, copy `powerlevel10k/config/p10k-lean.zsh` from the cloned repo and set `POWERLEVEL9K_TRANSIENT_PROMPT=always` and `POWERLEVEL9K_INSTANT_PROMPT=verbose` in it.

- [ ] **Step 3: Write Dockerfile.zsh-omz**

```dockerfile
FROM tcb-test-base
USER root
RUN apt-get update && apt-get install -y --no-install-recommends zsh git curl \
    && rm -rf /var/lib/apt/lists/*
USER probeuser
RUN sh -c "$(curl -fsSL https://raw.githubusercontent.com/ohmyzsh/ohmyzsh/master/tools/install.sh)" "" --unattended
RUN echo "set-option -g default-shell /usr/bin/zsh" > ~/.tmux.conf
```

- [ ] **Step 4: Write Dockerfile.fish**

```dockerfile
FROM tcb-test-base
USER root
RUN apt-get update && apt-get install -y --no-install-recommends fish \
    && rm -rf /var/lib/apt/lists/*
USER probeuser
RUN echo "set-option -g default-shell /usr/bin/fish" > ~/.tmux.conf
```

- [ ] **Step 5: Write Dockerfile.vim**

```dockerfile
FROM tcb-test-base
USER root
RUN apt-get update && apt-get install -y --no-install-recommends vim \
    && rm -rf /var/lib/apt/lists/*
USER probeuser
# Entrypoint starts tmux with vim running in the pane
RUN echo "set-option -g default-command vim" > ~/.tmux.conf
```

- [ ] **Step 6: Write Dockerfile.python-repl**

```dockerfile
FROM tcb-test-base
USER root
RUN apt-get update && apt-get install -y --no-install-recommends python3 \
    && rm -rf /var/lib/apt/lists/*
USER probeuser
RUN echo "set-option -g default-command python3" > ~/.tmux.conf
```

- [ ] **Step 7: Write Dockerfile.node-repl**

```dockerfile
FROM tcb-test-base
USER root
RUN apt-get update && apt-get install -y --no-install-recommends nodejs \
    && rm -rf /var/lib/apt/lists/*
USER probeuser
RUN echo "set-option -g default-command node" > ~/.tmux.conf
```

- [ ] **Step 8: Write Dockerfile.running-proc**

```dockerfile
FROM tcb-test-base
# bash running 'cat' — a process that reads stdin with no line editor
USER probeuser
RUN echo "set-option -g default-command cat" > ~/.tmux.conf
```

- [ ] **Step 9: Write Dockerfile.tmux-tpm**

```dockerfile
FROM tcb-test-base
USER root
RUN apt-get update && apt-get install -y --no-install-recommends git \
    && rm -rf /var/lib/apt/lists/*
USER probeuser
RUN git clone --depth=1 https://github.com/tmux-plugins/tpm ~/.tmux/plugins/tpm
RUN printf "set -g @plugin 'tmux-plugins/tpm'\nset -g @plugin 'tmux-plugins/tmux-sensible'\nrun '~/.tmux/plugins/tpm/tpm'\n" > ~/.tmux.conf
```

- [ ] **Step 10: Create configs directory and placeholder p10k config**

```bash
mkdir -p tests/tmux-assumptions/configs
```

Write a minimal `tests/tmux-assumptions/configs/p10k.zsh` — this can be generated later with `p10k configure` inside the container, but a minimal version enables the features we care about (transient prompt).

- [ ] **Step 11: Build all images and verify**

```bash
cd tests/tmux-assumptions
for df in Dockerfile.*; do
    name="${df#Dockerfile.}"
    [ "$name" = "base" ] && continue
    echo "Building tcb-test-$name..."
    docker build -f "$df" -t "tcb-test-$name" .
done
```

- [ ] **Step 12: Commit**

```bash
git add tests/tmux-assumptions/Dockerfile.* tests/tmux-assumptions/configs/
git commit -m "feat: add all environment Docker images"
```

---

### Task 9: Remaining send-keys probes

Write all remaining send-keys probes (02-14). Each follows the same pattern as 01.

**Files:**
- Create: `tests/tmux-assumptions/probe/send-keys/02-special-characters.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/03-escape-sequences.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/04-newline.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/05-multiline.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/06-unicode.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/07-nonprinting.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/08-long-text.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/09-rapid-fire.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/10-to-partial-input.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/11-to-completion-menu.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/12-to-search-mode.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/13-to-heredoc-prompt.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/14-to-raw-mode-process.sh`

Each probe should follow the pattern established in 01-literal-text.sh:
1. Source harness
2. Set PROBE_NAME
3. wait_stable for shell readiness
4. capture_pane before
5. Perform the specific send-keys action
6. wait_stable
7. capture_pane after
8. compute_diff
9. emit_result

Key implementation notes for specific probes:

- **02-special-characters**: Send `echo "hello" | cat; ls 'foo' $HOME \n \\` — characters that have meaning in shell
- **03-escape-sequences**: Send `\x1b[31mred\x1b[0m` — a CSI color sequence. Use `printf` to construct the bytes and pass to send_keys.
- **04-newline**: Use `send_keys_raw` for the Enter key: `send_keys "$PROBE_PANE" "echo hello"` then `send_keys_raw "$PROBE_PANE" Enter`
- **05-multiline**: Send text containing literal newlines
- **06-unicode**: Send emoji (🎉), CJK (日本語), combining characters (e\u0301)
- **07-nonprinting**: Send zero-width space (U+200B), zero-width joiner (U+200D), PUA chars (U+E000), BEL (0x07), other control chars
- **08-long-text**: Send a string of 200+ characters (wider than 120 col terminal)
- **09-rapid-fire**: Send 10 separate send-keys calls with no delay between them
- **10-to-partial-input**: Send "echo " first, wait_stable, then send "hello" — testing append to existing input
- **11-to-completion-menu**: Send "ls " then Tab Tab (via send_keys_raw) to trigger completion, then send literal text. Use setup_failed if completion doesn't activate.
- **12-to-search-mode**: Send Ctrl-R (via send_keys_raw) to enter reverse search, then send literal text. Use setup_failed if not applicable.
- **13-to-heredoc-prompt**: Send `cat <<EOF` + Enter, then send literal text to the continuation prompt
- **14-to-raw-mode-process**: In environments where the pane runs a program (cat, python, vim), send literal text. In shell environments, start `cat` first, then send text.

- [ ] **Step 1: Write probes 02-07** (character/encoding focused)

Write each probe file following the pattern and notes above.

- [ ] **Step 2: Run probes 02-07 against bash to verify they produce valid JSON**

```bash
cd tests/tmux-assumptions
for probe in probe/send-keys/0{2,3,4,5,6,7}-*.sh; do
    echo "--- $(basename "$probe") ---"
    docker run --rm -e PROBE_ENV=bash -e PROBE_NAME="$(basename "$probe" .sh)" \
        -v "$(pwd)/probe:/opt/probe/scripts:ro" \
        tcb-test-bash "/opt/probe/scripts/send-keys/$(basename "$probe")"
    echo ""
done
```

- [ ] **Step 3: Commit probes 02-07**

```bash
git add tests/tmux-assumptions/probe/send-keys/
git commit -m "feat: add send-keys probes 02-07 (special chars, escapes, unicode, nonprinting)"
```

- [ ] **Step 4: Write probes 08-14** (state/context focused)

Write each probe file following the pattern and notes above.

- [ ] **Step 5: Run probes 08-14 against bash to verify**

Same pattern as step 2 but for probes 08-14.

- [ ] **Step 6: Commit probes 08-14**

```bash
git add tests/tmux-assumptions/probe/send-keys/
git commit -m "feat: add send-keys probes 08-14 (long text, rapid fire, pane state variations)"
```

---

### Task 10: Capture-pane probes

Write all capture-pane probes (01-12).

**Files:**
- Create: `tests/tmux-assumptions/probe/capture-pane/01-idle-prompt.sh` through `12-ansi-sequence-coverage.sh`

Key implementation notes:

- **01-idle-prompt**: Just capture — no action. Record what an idle prompt looks like.
- **02-after-command**: send_keys_raw Enter after `echo hello`, wait_stable, capture.
- **03-scrollback-stability**: capture, wait 500ms, capture again, diff them. The diff is the result — any non-empty diff means scrollback is unstable.
- **04-scrollback-vs-visible**: Use `tmux capture-pane -p -S -500` vs `tmux capture-pane -p` and diff.
- **05-escape-modes**: Compare `capture_pane` (-p) vs `capture_pane_escapes` (-e). Record both and the diff.
- **06-long-output**: Run `seq 1 1000` via send_keys_raw, wait, capture with `-S -1000`.
- **07-mid-command**: Run `sleep 5` via send_keys_raw, capture immediately (before it finishes).
- **08-after-clear**: Run `clear` or send Ctrl-L, capture. Compare to pre-clear capture.
- **09-after-resize**: Capture, `tmux resize-pane -x 80 -y 24`, capture again.
- **10-content-stabilization**: Run `echo hello`, then capture every 50ms and record when content stops changing. Output includes timestamps.
- **11-prompt-detection**: Capture at idle. Record which line the prompt is on, what it looks like, whether it's the last non-empty line.
- **12-ansi-sequence-coverage**: Capture with `-e`, extract all escape sequences found, categorize them (CSI, OSC, charset, etc.).

- [ ] **Step 1: Write all 12 capture-pane probes**
- [ ] **Step 2: Run against bash to verify valid JSON output**
- [ ] **Step 3: Commit**

```bash
git add tests/tmux-assumptions/probe/capture-pane/
git commit -m "feat: add capture-pane probes 01-12"
```

---

### Task 11: Pipe-pane probes

Write all pipe-pane probes (01-06).

**Files:**
- Create: `tests/tmux-assumptions/probe/pipe-pane/01-idle.sh` through `06-input-vs-output.sh`

Key implementation notes:

- Pipe-pane writes to a file. Start it with `tmux pipe-pane -t $PROBE_PANE "cat > /tmp/pipe-output"`.
- Stop it with `tmux pipe-pane -t $PROBE_PANE ""`.
- Read the pipe output file and include it in the result alongside the capture-pane data.
- **05-timing**: Use timestamps. Before starting pipe-pane, record epoch. After action, record epoch. Read pipe output and compare timing of data arrival.

- [ ] **Step 1: Write all 6 pipe-pane probes**
- [ ] **Step 2: Run against bash to verify valid JSON output**
- [ ] **Step 3: Commit**

```bash
git add tests/tmux-assumptions/probe/pipe-pane/
git commit -m "feat: add pipe-pane probes 01-06"
```

---

### Task 12: tmux-config probes

Write all tmux-config probes (01-04). These run against bash only and toggle tmux settings.

**Files:**
- Create: `tests/tmux-assumptions/probe/tmux-config/01-escape-time.sh` through `04-set-clipboard.sh`

Key implementation notes:

- Each probe runs the same test action (e.g. send an escape sequence) multiple times with different tmux option values.
- Use `tmux set-option -g escape-time 0`, run probe, then `tmux set-option -g escape-time 500`, run probe again.
- The JSON output should include multiple sub-results or separate entries for each config value tested.

- [ ] **Step 1: Write all 4 tmux-config probes**
- [ ] **Step 2: Run against bash to verify valid JSON output**
- [ ] **Step 3: Commit**

```bash
git add tests/tmux-assumptions/probe/tmux-config/
git commit -m "feat: add tmux-config probes 01-04"
```

---

### Task 13: Full end-to-end run and first observation

Run the complete suite across all environments, generate reports, and review the output.

- [ ] **Step 1: Build all Docker images**

```bash
cd tests/tmux-assumptions
docker build -f Dockerfile.base -t tcb-test-base .
for df in Dockerfile.*; do
    name="${df#Dockerfile.}"
    [ "$name" = "base" ] && continue
    docker build -f "$df" -t "tcb-test-$name" .
done
```

- [ ] **Step 2: Run full suite**

```bash
./run-probes.sh --parallel 4
```

- [ ] **Step 3: Generate reports**

```bash
./generate-report.sh
```

- [ ] **Step 4: Review matrix.md and discoveries.md**

Read `results/matrix.md` and `results/discoveries.md`. This is the first observation pass — every result is ground truth data, not a pass/fail.

- [ ] **Step 5: Commit reports (optional — or just review and iterate)**

The raw results in `results/` are gitignored. The reports are the human-readable output. Decide whether to commit a snapshot of the first run's reports as a baseline.

```bash
git add results/matrix.md results/discoveries.md
git commit -m "docs: first observation run — tmux assumption behavior matrix"
```

---

### Task 14: Delete .gitkeep files

Now that real probe files exist in each directory, the placeholder files are no longer needed.

- [ ] **Step 1: Remove .gitkeep files**

```bash
find tests/tmux-assumptions -name '.gitkeep' -delete
```

- [ ] **Step 2: Commit**

```bash
git add -u tests/tmux-assumptions/
git commit -m "chore: remove .gitkeep placeholders"
```
