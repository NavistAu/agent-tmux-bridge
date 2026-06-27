use tb_core::output::{emit, ListResponse};
use tb_core::pane;

pub fn run(show_all: bool, plain: bool, report: bool, ns: Option<&str>, all_ns: bool) {
    let panes = match pane::list_panes() {
        Ok(p) => p,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let panes = pane::filter_by_ns(panes, ns, all_ns);

    let panes = if show_all {
        panes
    } else {
        panes.into_iter().filter(|p| p.name.is_some()).collect()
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
        emit(&ListResponse { panes }, report);
    }
}
