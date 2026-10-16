use crate::docker::*;

/// Puts `$PANE` into tmux copy-mode, which sets `#{pane_in_mode}` — a
/// native tmux pane state, not dependent on anything running inside the
/// pane. `classify` treats `pane_in_mode` exactly like `alternate_on` (spec
/// §1's existing `tui_beats_ssh` test covers both), so this produces a
/// `tui`-classified pane without needing a full-screen program installed —
/// the integration base image (`Dockerfile.base`) has none (no `vim`,
/// `less`, etc.).
fn enter_copy_mode(pane_var: &str) -> TestStep<'static> {
    // Leaked to satisfy TestStep<'static> — fine for a handful of test-only
    // strings never freed until process exit.
    let cmd = Box::leak(format!("tmux copy-mode -t {pane_var}").into_boxed_str());
    TestStep::Shell(cmd)
}

/// Switches `$PANE`'s terminal to the alternate screen, which sets
/// `#{alternate_on}` — what a full-screen program does on start — without
/// putting the pane in a tmux mode, so writes are still admitted.
fn enter_alt_screen(pane_var: &str) -> TestStep<'static> {
    let cmd = Box::leak(
        format!("tmux send-keys -t {pane_var} \"printf '\\\\033[?1049h'\" Enter").into_boxed_str(),
    );
    TestStep::Shell(cmd)
}

/// Writes a Claude session registry fixture (spec §2/§3) under
/// `~/.claude/sessions/` claiming `$PANE1` as its pane, so `$PANE1`
/// resolves to a peer named `peer-1` with status `idle`. `$HOME` inside the
/// integration container is `/home/probeuser` (see `Dockerfile.base`), and
/// `CLAUDE_CONFIG_DIR` is unset, so `session::config_dir()` falls back to
/// `~/.claude` — no env var setup needed, unlike `test_unmark_without_name_
/// uses_current_pane`'s `$TMUX_PANE` export.
///
/// Also binds a real Unix domain socket at the path the fixture claims as
/// `messagingSocketPath` — reachability now requires one to exist on disk
/// (see `session::is_bound_socket`), not just a registry entry. `python3`
/// binds and immediately closes it: the special file stays on disk after
/// close (POSIX doesn't unlink on close), which is all `is_bound_socket`
/// checks for. `python3` is installed in the integration image
/// (`Dockerfile.integration`); no other socket-capable tool is guaranteed
/// there.
///
/// A `TestStep::Shell` step, note, produces no entry in `docker_test`'s
/// returned `Vec<CommandResult>` — only `TestStep::Tcb` steps do. Tests
/// below index `results[]` by *Tcb-step position only*, skipping this step
/// entirely, the same convention `test_list.rs`'s `TestStep::Shell` steps
/// already rely on.
pub(crate) fn write_agent_fixture_for_pane1() -> TestStep<'static> {
    TestStep::Shell(
        r#"
PANE1_ID=$(tmux display-message -t $PANE1 -p '#{pane_id}')
mkdir -p ~/.claude/sessions
python3 -c "import socket; s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM); s.bind('/home/probeuser/.claude/sessions/9001.sock'); s.close()"
cat > ~/.claude/sessions/9001.json <<EOF
{"name":"peer-1","sessionId":"sid-1","kind":"interactive","cwd":"/home/probeuser","status":"idle","tmux":"main:@1.$PANE1_ID","messagingSocketPath":"/home/probeuser/.claude/sessions/9001.sock"}
EOF
"#,
    )
}

#[test]
fn status_reports_kind_agent_peer_and_peer_status() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "agent-pane", "--pane", "$PANE1"]), // [0]
        write_agent_fixture_for_pane1(),
        TestStep::Tcb(&["status", "agent-pane", "--format", "json"]), // [1]
        TestStep::Tcb(&["status", "agent-pane", "-v", "--format", "json"]), // [2]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["kind"], "agent");
    assert_eq!(json["peer"], "peer-1");
    assert_eq!(json["peer_status"], "idle");
    assert!(
        json.get("session_id").is_none(),
        "session_id is level >= 1: {json}"
    );

    results[2].assert_success();
    let json = results[2].json();
    assert_eq!(json["session_id"], "sid-1");
    assert_eq!(json["peer_cwd"], "/home/probeuser");
}

#[test]
fn list_shows_agent_kind_for_claude_pane_and_tui_for_vim() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "agent-pane", "--pane", "$PANE1"]), // [0]
        write_agent_fixture_for_pane1(),
        TestStep::Tcb(&["mark", "vim-pane", "--pane", "$PANE2"]), // [1]
        enter_copy_mode("$PANE2"),
        TestStep::Sleep(200),
        TestStep::Tcb(&["list", "--all", "--format", "json"]), // [2]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();
    let json = results[2].json();
    let panes = json["panes"].as_array().unwrap();
    let agent_pane = panes
        .iter()
        .find(|p| p["name"] == "agent-pane")
        .expect("agent-pane should be listed");
    assert_eq!(agent_pane["kind"], "agent");

    let vim_pane = panes
        .iter()
        .find(|p| p["name"] == "vim-pane")
        .expect("vim-pane should be listed");
    assert_eq!(vim_pane["kind"], "tui");
}

#[test]
fn send_read_run_start_refuse_on_agent_pane_without_force() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "agent-pane", "--pane", "$PANE1"]), // [0]
        write_agent_fixture_for_pane1(),
        TestStep::Tcb(&["send", "agent-pane", "echo hi"]), // [1]
        TestStep::Tcb(&["read", "agent-pane"]),            // [2]
        TestStep::Tcb(&["run", "agent-pane", "echo hi"]),  // [3]
        TestStep::Tcb(&["start", "agent-pane", "echo hi"]), // [4]
    ]);

    results[0].assert_success();
    for (i, result) in results.iter().enumerate().skip(1) {
        result.assert_failure();
        let stderr = &result.stderr;
        assert!(
            stderr.contains("peer-1"),
            "step {i} error should name the peer: {stderr}"
        );
        assert!(
            stderr.contains("SendMessage"),
            "step {i} error should point at SendMessage: {stderr}"
        );
        assert!(
            stderr.contains("--force"),
            "step {i} error should point at --force: {stderr}"
        );
    }
}

#[test]
fn force_bypasses_guard_and_response_carries_peer() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "agent-pane", "--pane", "$PANE1"]), // [0]
        write_agent_fixture_for_pane1(),
        TestStep::Tcb(&[
            "send",
            "agent-pane",
            "echo hi",
            "--force",
            "--format",
            "json",
        ]), // [1]
        TestStep::Tcb(&["read", "agent-pane", "--force", "--format", "json"]), // [2]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["peer"], "peer-1");
    assert_eq!(json["peer_status"], "idle");

    results[2].assert_success();
    let json = results[2].json();
    assert_eq!(json["peer"], "peer-1");
}

#[test]
fn forced_start_text_format_is_still_a_bare_handle() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "agent-pane", "--pane", "$PANE1"]), // [0]
        write_agent_fixture_for_pane1(),
        TestStep::Tcb(&["start", "agent-pane", "echo hi", "--force"]), // [1]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let stdout = results[1].stdout.trim();
    assert!(
        !stdout.contains('\n') && !stdout.contains("peer-1") && !stdout.contains('='),
        "forced `tb start` text output must stay a bare handle, no peer leak: {stdout:?}"
    );

    // But --format json on the same forced start does carry peer.
    let json_results = docker_test(&[
        TestStep::Tcb(&["mark", "agent-pane2", "--pane", "$PANE1"]), // [0]
        write_agent_fixture_for_pane1(),
        TestStep::Tcb(&[
            "start",
            "agent-pane2",
            "echo hi",
            "--force",
            "--format",
            "json",
        ]), // [1]
    ]);
    json_results[0].assert_success();
    json_results[1].assert_success();
    let json = json_results[1].json();
    assert_eq!(json["peer"], "peer-1");
}

#[test]
fn signal_status_and_list_are_not_guarded_on_agent_pane() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "agent-pane", "--pane", "$PANE1"]), // [0]
        write_agent_fixture_for_pane1(),
        TestStep::Tcb(&["signal", "agent-pane", "C-c"]), // [1]
        TestStep::Tcb(&["status", "agent-pane", "--format", "json"]), // [2]
        TestStep::Tcb(&["list", "--format", "json"]),    // [3]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();
    results[3].assert_success();
}

/// The headline degradation test (spec §"Degradation", verification
/// criterion 8): a fresh container's `useradd -m` home has no `~/.claude`
/// at all — not an empty `sessions/` dir, no directory whatsoever — so
/// `session::config_dir().join("sessions")` doesn't exist. No step here
/// writes a registry fixture, unlike every other test in this file. Every
/// command this tranche touches (`list`, `status`, and the four guarded
/// drivers) must behave exactly as it did before this tranche: no `agent`
/// kind, no `peer`/`peer_status` fields anywhere, and the four normally-
/// guarded commands succeed with no `--force` at all.
///
/// `mark`/`unmark`/`clear`/`prune`/`signal` are not included: none of them
/// import `tb_core::session` (verified by grep — only `list`/`status`/
/// `send`/`read`/`run`/`start`, via `pane::list_panes` or
/// `session::guard_agent_pane`, ever consult the registry), so registry
/// absence cannot affect them structurally and a docker round-trip to
/// reconfirm that would just be slow, not informative.
#[test]
fn registry_entirely_absent_every_command_behaves_pre_tranche() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "plain-pane", "--pane", "$PANE1"]), // [0]
        TestStep::Tcb(&["list", "--all", "--format", "json"]),      // [1]
        TestStep::Tcb(&["status", "plain-pane", "--format", "json"]), // [2]
        TestStep::Tcb(&["send", "plain-pane", "echo hi", "--format", "json"]), // [3]
        TestStep::Tcb(&["read", "plain-pane", "--format", "json"]), // [4]
        TestStep::Tcb(&["run", "plain-pane", "echo hi", "--format", "json"]), // [5]
        TestStep::Tcb(&["start", "plain-pane", "sleep 1", "--format", "json"]), // [6]
    ]);

    for (i, r) in results.iter().enumerate() {
        r.assert_success();
        let _ = i;
    }

    let list = results[1].json();
    let panes = list["panes"].as_array().unwrap();
    let plain = panes
        .iter()
        .find(|p| p["name"] == "plain-pane")
        .expect("plain-pane should be listed");
    assert_ne!(
        plain["kind"], "agent",
        "no registry entry claims this pane: {plain}"
    );

    for (label, r) in [
        ("status", &results[2]),
        ("send", &results[3]),
        ("read", &results[4]),
        ("run", &results[5]),
        ("start", &results[6]),
    ] {
        let json = r.json();
        assert!(
            json.get("peer").is_none(),
            "{label}: registry absent, no peer should ever appear: {json}"
        );
        assert!(
            json.get("peer_status").is_none(),
            "{label}: registry absent, no peer_status should ever appear: {json}"
        );
    }
}

#[test]
fn non_claude_tui_pane_is_unaffected_by_the_guard() {
    // A TUI-like pane (alternate screen on) with no registry entry claiming
    // it must behave exactly as it did before this tranche: classified
    // `tui`, not `agent`, and never refused by the guard even without
    // --force.
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "tui-pane", "--pane", "$PANE1"]), // [0]
        enter_alt_screen("$PANE1"),
        TestStep::Sleep(300),
        TestStep::Tcb(&["read", "tui-pane"]), // [1]
        TestStep::Tcb(&["status", "tui-pane", "--format", "json"]), // [2]
        TestStep::Tcb(&["send", "tui-pane", "echo hi", "--format", "json"]), // [3]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();
    let json = results[2].json();
    assert_eq!(json["kind"], "tui");
    assert!(json.get("peer").is_none(), "no registry entry: {json}");
    assert!(
        json.get("pane_mode").is_none(),
        "alt screen is not a tmux mode: {json}"
    );

    results[3].assert_success();
    let json = results[3].json();
    assert!(
        json.get("peer").is_none(),
        "unguarded non-agent pane should carry no peer: {json}"
    );
}

#[test]
fn writes_refuse_on_pane_in_copy_mode() {
    // In copy-mode, sent keys run as copy-mode bindings — `t`, `/` and others
    // open blocking prompts that capture the user's client — so every write
    // must refuse, however fresh the caller's view.
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "cm-pane", "--pane", "$PANE1"]), // [0]
        enter_copy_mode("$PANE1"),
        TestStep::Sleep(200),
        TestStep::Tcb(&["read", "cm-pane"]), // [1]
        TestStep::Tcb(&["status", "cm-pane", "--format", "json"]), // [2]
        TestStep::Tcb(&["send", "cm-pane", "cat /tmp/x"]), // [3]
        TestStep::Tcb(&["run", "cm-pane", "echo hi"]), // [4]
        TestStep::Tcb(&["start", "cm-pane", "echo hi"]), // [5]
        TestStep::Tcb(&["submit", "cm-pane"]), // [6]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();
    assert_eq!(results[2].json()["pane_mode"], "copy-mode");
    for result in &results[3..] {
        result.assert_failure();
        assert!(
            result.stderr.contains("is in tmux copy-mode"),
            "expected a copy-mode refusal: {}",
            result.stderr
        );
    }
}
