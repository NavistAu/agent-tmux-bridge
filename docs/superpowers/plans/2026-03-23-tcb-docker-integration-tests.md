# Docker-Based Integration Tests Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Move tcb integration tests into Docker containers so each test gets an isolated tmux server, filesystem, and automatic cleanup — eliminating session leaks, shared state races, and file descriptor exhaustion.

**Architecture:** Each integration test calls `docker run` with the tcb binary mounted, runs test commands inside the container, and parses stdout. The container has tmux, a shell, and the tcb binary. When `docker run` returns, the container is removed (`--rm`) and everything is cleaned up. No shared tmux server, no shared `/tmp` files, no stale sessions.

**Tech Stack:** Rust, Docker, existing `tcb-test-bash` image (extended with tcb binary)

**Spec:** No separate spec — this is an infrastructure improvement to the existing test suite.

**Context:** The current integration tests create tmux sessions on the host, which causes:
- Stale sessions if tests panic (RAII Drop helps but isn't guaranteed)
- Shared state races on `/tmp/tcb-signatures.json` and `/tmp/tcb-handles/`
- File descriptor exhaustion when running in parallel (too many tmux sessions)
- Tests interfere with the user's real tmux sessions (pane listing, etc.)

The tmux assumption test suite already runs probes in Docker via `docker run`. This plan applies the same pattern to the Rust integration tests.

---

## File Structure

```
Create:
  tests/tmux-assumptions/Dockerfile.integration   # Image with tmux + tcb binary + test scripts
  src/cli/crates/tcb/tests/integration/docker.rs  # Docker test runner helpers

Modify:
  src/cli/crates/tcb/tests/integration/helpers.rs  # Add docker_run() helper, keep host helpers for non-docker tests
  src/cli/crates/tcb/tests/integration/test_run.rs
  src/cli/crates/tcb/tests/integration/test_start.rs
  src/cli/crates/tcb/tests/integration/test_async.rs
  src/cli/crates/tcb/tests/integration/test_send.rs
  src/cli/crates/tcb/tests/integration/test_read.rs
  src/cli/crates/tcb/tests/integration/test_mark.rs
  src/cli/crates/tcb/tests/integration/test_list.rs
  src/cli/crates/tcb/tests/integration/test_registration_gate.rs
  src/cli/crates/tcb/tests/integration/test_probe.rs
  src/cli/crates/tcb/tests/integration/test_vault.rs

Keep unchanged:
  src/cli/crates/tcb/tests/integration/test_heuristic.rs  # Pure unit-style, no tmux needed
  src/cli/crates/tcb/tests/integration/test_tmux_assumptions.rs  # Already Docker-based
```

---

### Task 1: Integration test Docker image

**Files:**
- Create: `tests/tmux-assumptions/Dockerfile.integration`

The image needs: tmux, bash, python3 (for process change tests), the tcb and tcb-vault binaries.

```dockerfile
FROM tcb-test-base

USER root
RUN apt-get update && apt-get install -y --no-install-recommends python3 \
    && rm -rf /var/lib/apt/lists/*
USER probeuser

# tcb and tcb-vault binaries are mounted at runtime via -v
# Entrypoint: start tmux, run the test script passed as argument
```

The entrypoint from the base image starts tmux and runs a script. For integration tests, the "script" will be a small shell wrapper that:
1. Starts tmux with a session
2. Splits into two panes
3. Runs the tcb commands passed as arguments
4. Outputs JSON results

- [ ] **Step 1: Write Dockerfile.integration**
- [ ] **Step 2: Write `tests/tmux-assumptions/integration-entrypoint.sh`** — starts tmux session with 2 panes, exports pane IDs, runs the test script
- [ ] **Step 3: Build and verify the image**
- [ ] **Step 4: Commit**

---

### Task 2: Docker test runner helper

**Files:**
- Create: `src/cli/crates/tcb/tests/integration/docker.rs`
- Modify: `src/cli/crates/tcb/tests/integration/main.rs`

A helper module that provides:

```rust
/// Run a sequence of tcb commands inside a Docker container.
/// Returns the stdout of the last command.
pub fn docker_tcb_test(commands: &[&[&str]]) -> Vec<serde_json::Value> {
    // 1. Build a test script from the commands
    // 2. docker run --rm with:
    //    - tcb binary mounted at /usr/local/bin/tcb
    //    - tcb-vault binary mounted at /usr/local/bin/tcb-vault
    //    - test script passed as argument
    // 3. Parse each command's JSON output
    // 4. Return results
}
```

Each test becomes something like:
```rust
#[test]
fn test_run_echo() {
    let results = docker_tcb_test(&[
        &["mark", "testpane", "--pane", "test:0.0"],
        &["run", "testpane", "echo hello"],
    ]);
    let run_result = &results[1];
    assert!(run_result["diff"].as_str().unwrap().contains("+hello"));
}
```

- [ ] **Step 1: Write docker.rs with `docker_tcb_test` helper**
- [ ] **Step 2: Add `mod docker;` to main.rs**
- [ ] **Step 3: Write one test using it to verify the pattern works**
- [ ] **Step 4: Commit**

---

### Task 3: Migrate run/send/read tests

**Files:**
- Modify: `test_run.rs`, `test_send.rs`, `test_read.rs`

Convert each test to use `docker_tcb_test` instead of host tmux sessions.

- [ ] **Step 1: Convert test_run.rs** — test_run_echo, test_run_multiline_output, test_run_refuses_unregistered_pane
- [ ] **Step 2: Convert test_send.rs** — test_send_text_appears_in_pane
- [ ] **Step 3: Convert test_read.rs** — test_read_registered_pane
- [ ] **Step 4: Run converted tests, verify they pass**
- [ ] **Step 5: Commit**

---

### Task 4: Migrate start/async tests

**Files:**
- Modify: `test_start.rs`, `test_async.rs`

These tests need async command lifecycle (start → poll → await/cancel). The Docker container stays alive for the full sequence.

- [ ] **Step 1: Convert test_start.rs** — start, poll running, poll completed, plain output
- [ ] **Step 2: Convert test_async.rs** — await, await completed, cancel, run still works
- [ ] **Step 3: Run converted tests, verify they pass**
- [ ] **Step 4: Commit**

---

### Task 5: Migrate mark/list/registration/probe/vault tests

**Files:**
- Modify: `test_mark.rs`, `test_list.rs`, `test_registration_gate.rs`, `test_probe.rs`, `test_vault.rs`

Probe tests need the signature file isolated per container (automatic with Docker). Vault tests need both tcb and tcb-vault in the container.

- [ ] **Step 1: Convert test_mark.rs**
- [ ] **Step 2: Convert test_list.rs**
- [ ] **Step 3: Convert test_registration_gate.rs**
- [ ] **Step 4: Convert test_probe.rs** — probe and mode operations (single test, sequential)
- [ ] **Step 5: Convert test_vault.rs** — vault operations (single test, sequential, needs tcb-vault binary mounted)
- [ ] **Step 6: Run all converted tests**
- [ ] **Step 7: Commit**

---

### Task 6: Remove host-based test infrastructure

**Files:**
- Modify: `helpers.rs`

Remove `TestSession`, `setup_test_session`, `unique_session_name` — no longer needed. Keep `tcb_bin()` for the Docker helper to find the binary to mount.

- [ ] **Step 1: Remove host session code from helpers.rs**
- [ ] **Step 2: Verify all tests still pass**
- [ ] **Step 3: Commit**

---

### Task 7: Enable parallel execution

With Docker isolation, tests can run fully parallel without races.

- [ ] **Step 1: Run full suite with default parallelism (no --test-threads)**
- [ ] **Step 2: Verify no failures, no stale containers**
- [ ] **Step 3: Run `docker ps -a` to confirm no leftover containers**
- [ ] **Step 4: Commit any final fixes**

---

### Notes

- Docker commands need `dangerouslyDisableSandbox: true` in Claude Code (the Docker socket isn't in the sandbox allowlist)
- `cargo test` invokes `docker run` which invokes tmux inside the container — three layers, but each `docker run` is isolated
- The `--rm` flag ensures containers are removed on exit regardless of how the test ends
- Test parallelism is limited only by Docker's capacity, not by shared tmux state
- The `test_heuristic` tests don't need Docker (pure unit tests, no tmux) — leave them as-is
- The `test_tmux_assumptions` tests are already Docker-based — leave them as-is
