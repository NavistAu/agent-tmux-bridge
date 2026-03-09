use tcb_core::output::{print_json, ListResponse};
use tcb_core::pane;

pub fn run(plain: bool) {
    let panes = match pane::list_panes() {
        Ok(p) => p,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if plain {
        println!(
            "{:<18}  {:<14}  {:<20}  {:<14}  {}",
            "PANE", "NAME", "CMD", "CWD", "LOCKED"
        );
        for p in &panes {
            println!(
                "{:<18}  {:<14}  {:<20}  {:<14}  {}",
                p.id,
                p.name.as_deref().unwrap_or("-"),
                p.cmd,
                p.cwd,
                p.locked.as_deref().unwrap_or("-"),
            );
        }
    } else {
        print_json(&ListResponse { panes });
    }
}
