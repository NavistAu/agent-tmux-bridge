use crate::helpers::*;
use std::process::Command;

#[test]
fn test_shell_init_outputs_script() {
    let tcb = tcb_bin();
    let output = Command::new(&tcb)
        .args(["shell-init"])
        .output()
        .expect("tcb shell-init failed");

    assert!(output.status.success());
    let script = String::from_utf8_lossy(&output.stdout);
    assert!(
        script.contains("__tcb_exec"),
        "script should define __tcb_exec function"
    );
    assert!(
        script.contains("@tcb_mode"),
        "script should set @tcb_mode pane option"
    );
    assert!(
        script.contains("wait-for"),
        "script should signal via tmux wait-for"
    );
}

#[test]
fn test_shell_init_with_shell_flag() {
    let tcb = tcb_bin();

    for shell in &["bash", "zsh"] {
        let output = Command::new(&tcb)
            .args(["shell-init", "--shell", shell])
            .output()
            .expect("tcb shell-init --shell failed");

        assert!(output.status.success(), "shell-init --shell {shell} failed");
        let script = String::from_utf8_lossy(&output.stdout);
        assert!(script.contains("__tcb_exec"));
    }
}

#[test]
fn test_shell_init_unsupported_shell() {
    let tcb = tcb_bin();
    let output = Command::new(&tcb)
        .args(["shell-init", "--shell", "fish"])
        .output()
        .expect("tcb shell-init --shell fish failed");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unsupported shell"));
}
