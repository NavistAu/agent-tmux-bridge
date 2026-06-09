const ZSH: &str = include_str!("../../../tb-core/shell/tb-integration.zsh");
const BASH: &str = include_str!("../../../tb-core/shell/tb-integration.bash");
const FISH: &str = include_str!("../../../tb-core/shell/tb-integration.fish");

/// Print the shell-integration snippet for the requested shell. When no shell
/// is given, detect from $SHELL (defaulting to bash).
pub fn run(shell: Option<&str>) {
    let detected;
    let shell_type = match shell {
        Some(s) => s,
        None => {
            detected = std::env::var("SHELL").unwrap_or_default();
            if detected.contains("zsh") {
                "zsh"
            } else if detected.contains("fish") {
                "fish"
            } else {
                "bash"
            }
        }
    };
    match shell_type {
        "zsh" => print!("{ZSH}"),
        "bash" => print!("{BASH}"),
        "fish" => print!("{FISH}"),
        other => {
            eprintln!("unsupported shell: {other}. Supported: zsh, bash, fish");
            std::process::exit(1);
        }
    }
}
