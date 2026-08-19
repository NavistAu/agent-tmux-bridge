# TODO

- **Stability misreads continuously-scrolling panes as settled.** When content
  scrolls (rather than redrawing in place), capture-pane's window shifts every
  line, near-all lines get classified volatile, and the volatile-line tolerance
  can report a busy pane as stable. Found while building `tb await --until`;
  documented in `docs/plans/2026-08-19-await-until.md`. Needs its own fix —
  deliberately left out of the surgical `--until` change.
- **`tb-vault --help` starts the daemon instead of printing help.** It binds
  `/tmp/claude/tb-vault-$UID.sock` and listens. Add normal clap help/version
  handling before daemonizing. Found during v2.0.0 release verification.
