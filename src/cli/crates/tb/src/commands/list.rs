use tb_core::output::{emit, ListResponse, OutputCtx};
use tb_core::pane;

pub fn run(show_all: bool, ctx: &OutputCtx, ns: Option<&str>, all_ns: bool) {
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

    emit(&ListResponse { panes }, ctx);
}
