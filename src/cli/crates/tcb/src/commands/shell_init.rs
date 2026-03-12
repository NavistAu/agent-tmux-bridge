const SHELL_SCRIPT: &str = include_str!("../../../tcb-core/shell/tcb-exec.sh");

pub fn run(shell: Option<&str>) {
    let detected;
    let shell_type = match shell {
        Some(s) => s,
        None => {
            detected = std::env::var("SHELL").unwrap_or_default();
            if detected.contains("zsh") {
                "zsh"
            } else {
                "bash"
            }
        }
    };

    match shell_type {
        "bash" | "zsh" => print!("{SHELL_SCRIPT}"),
        other => {
            eprintln!("unsupported shell: {other}. Supported: bash, zsh");
            std::process::exit(1);
        }
    }
}
