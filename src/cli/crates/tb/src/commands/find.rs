use tb_core::output::{emit, FindMatch, FindResponse};
use tb_core::pane;
use tb_core::tmux;

pub fn run(pattern: &str, plain: bool, report: bool) {
    let panes = match pane::list_panes() {
        Ok(p) => p,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let mut matches = Vec::new();
    for pane_info in panes {
        let content = match tmux::capture_pane(&pane_info.stable_id, 100) {
            Ok(c) => c,
            Err(_) => continue,
        };

        for line in content.lines() {
            if line.to_lowercase().contains(&pattern.to_lowercase()) {
                matches.push(FindMatch {
                    pane: pane_info.clone(),
                    matched_line: line.trim().to_string(),
                });
                break; // one match per pane
            }
        }
    }

    if plain {
        for m in &matches {
            println!(
                "{}  ({})\n  > {}",
                m.pane.id,
                m.pane.name.as_deref().unwrap_or("-"),
                m.matched_line
            );
        }
    } else {
        emit(&FindResponse { matches }, report);
    }
}
