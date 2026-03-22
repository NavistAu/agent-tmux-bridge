# Tmux Behavior Axioms for tcb Design

Distilled from 396 probe results across 11 environments (bash, zsh-vanilla, zsh-vi, zsh-p10k, zsh-omz, fish, vim, python-repl, node-repl, running-proc, tmux-tpm).

---

## 1. send-keys -l: Literal Text Delivery

### Axiom 1.1: Plain ASCII text arrives intact in all shell environments

`send-keys -l 'hello world'` appends the exact string to the prompt line in **all 11 environments**. The text appears in `capture-pane` output on the prompt line.

**Exception -- vim**: The `h` is consumed as a cursor-left command (vim is in normal mode by default). The visible capture shows ` world` on line 1 (the `hello` part gets split by vim's modal interpretation). The first character of any `send-keys -l` to vim enters a vim command, not insert-mode text.

**Design implication**: `send-keys -l` is safe for delivering ASCII text to any shell prompt. For vim/raw-mode apps, characters may be interpreted as commands.

### Axiom 1.2: Shell metacharacters are NOT interpreted by send-keys -l

Sending `echo "hello" | cat; ls 'foo' $HOME \n \\` via `send-keys -l` delivers the characters literally to the input line across **all environments**. The `-l` flag prevents tmux from interpreting special characters. The shell's line editor receives them as typed keystrokes.

**Holds in**: All 11 environments (the text appears verbatim on the prompt line).

**Design implication**: `send-keys -l` is safe for any printable ASCII. No escaping needed for shell metacharacters.

### Axiom 1.3: ANSI escape sequences sent via send-keys -l are consumed by the terminal emulator

Sending `ESC[31m red ESC[0m` via `send-keys -l`:
- **bash, zsh-vanilla, zsh-omz, tmux-tpm, python-repl**: The ESC byte is consumed by the terminal; capture shows `mredm` (the CSI parameters and `m` terminator remain, but the `ESC[` prefix is eaten, and the `31` and `0` are consumed as color commands). The visible text is corrupted.
- **fish**: Shows `[31mred[0m` -- fish renders the CSI bracket notation literally.
- **node-repl**: Shows just `red` -- the escape sequences are fully consumed as color changes.
- **zsh-p10k, running-proc**: Shows `^[[31mred^[[0m` -- the escape is displayed as `^[` literal notation.
- **zsh-vi**: The content disappears entirely (ESC enters vi normal mode, consuming everything).
- **vim**: No visible change (escape sequences are interpreted as vim commands).

**Design implication**: NEVER use ANSI escape sequences as delimiters or markers in text sent via `send-keys -l`. They will be consumed, mangled, or trigger mode changes depending on the environment. This rules out escape-based sentinel strategies.

### Axiom 1.4: Embedded newlines in send-keys -l act as Enter keypresses

Sending `line one\nline two` (with a real 0x0a byte) via `send-keys -l`:
- In **all shell environments**: The newline executes the first line as a command, then the second line appears on the new prompt.
- In **vim**: Creates a real newline in the buffer (insert mode).
- In **running-proc (cat)**: The newline is passed through as-is.

**Design implication**: Multiline text sent via `send-keys -l` will trigger command execution at each newline. To send multiline text without execution, each line must be sent separately and the newline avoided, or bracketed paste must be used.

### Axiom 1.5: Unicode (emoji, CJK, combining chars) survives in most environments

Sending `🎉 日本語 é` (emoji + CJK + combining character):
- **bash, tmux-tpm**: The emoji `🎉` is replaced with `:` (likely the shell's `$PS1` interpretation or locale issue), but CJK and combining chars survive. Hex shows `e697a5e69cace8aa9e 65cc81` (correct UTF-8 for 日本語 and e+combining acute).
- **fish, node-repl, python-repl, running-proc, zsh-p10k**: Full emoji, CJK, and combining chars all survive intact. Hex confirms correct UTF-8 bytes.
- **zsh-vanilla, zsh-vi, zsh-omz**: Unicode is mangled. Shows `<ffffffff>` placeholders or `????` for multi-byte chars. The zsh line editor (ZLE) corrupts non-ASCII in certain locale configurations.
- **vim**: No visible change (chars consumed as commands in normal mode).

**Design implication**: Unicode cannot be reliably used as markers/delimiters across all environments. zsh variants are particularly problematic with multi-byte Unicode in the line editor.

### Axiom 1.6: Non-printing characters (ZWSP, ZWJ, PUA, BEL) are unreliable as markers

Sending ZWSP (U+200B), ZWJ (U+200D), PUA (U+E000), BEL (0x07):
- **bash, tmux-tpm**: The prompt is truncated -- the `$` prompt character disappears. Non-printing chars disrupt the display. BEL causes an audible/visual bell.
- **fish**: Shows a trailing space after the prompt -- chars are rendered as zero-width but don't fully survive.
- **node-repl, python-repl**: ZWSP and ZWJ survive in hex (`e2808b e2808d`), PUA survives (`ee8080`). BEL does NOT appear in capture.
- **running-proc (cat)**: PUA survives (`ee8080`), BEL shows as `^G`. ZWSP/ZWJ are NOT present in capture.
- **zsh-vanilla, zsh-omz**: Shows `<ffffffff>` placeholders for each byte.
- **zsh-vi**: Shows `?????????` -- question marks for each char.
- **zsh-p10k**: ZWSP, ZWJ, PUA survive in hex. BEL shows as `^G`.
- **vim**: No visible change.

**Design implication**: Non-printing characters CANNOT be used as reliable sentinel markers. BEL (0x07) is consumed by the terminal bell. ZWSP/ZWJ may survive in some REPLs but are stripped/mangled by shells. PUA chars have slightly better survival but are still unreliable in zsh variants. **There is no single non-printing character that survives intact across all environments in capture-pane output.**

### Axiom 1.7: Long text wraps correctly across all environments

200-character strings wrap at terminal width (120 cols). All environments handle wrapping correctly -- the text is fully recoverable from `capture-pane`. No truncation or loss observed.

**Design implication**: Long command text is safe. Capture-pane correctly joins wrapped lines.

### Axiom 1.8: Rapid-fire send-keys calls preserve ordering

10 separate `send-keys -l` calls (digits 0-9) with no delay arrive in order as `0123456789` in **all 11 environments**.

**Design implication**: Multiple sequential `send-keys` calls are safe. No need for delays between sends.

### Axiom 1.9: Appending to partial input works reliably

Sending `echo ` first, waiting, then sending `hello` produces `echo hello` on the prompt in **all shell environments**. Vim also appends correctly in insert mode.

**Design implication**: Incremental text delivery works. Can build up commands piece by piece.

---

## 2. send-keys: State-Dependent Behavior

### Axiom 2.1: Tab completion menus don't interfere with send-keys in bash

In bash and tmux-tpm, sending text while tab completion is active dismisses the menu and appends the text (`ls .abc`). Most other environments failed to trigger a completion menu in the test setup.

**Design implication**: send-keys works through completion menus in bash, but the behavior in other shells is untested.

### Axiom 2.2: Reverse-i-search mode accepts literal text as search input

In bash, python-repl, and tmux-tpm, text sent via `send-keys -l` while in reverse-i-search mode becomes the search query (shows `(failed reverse-i-search)'echo':`). Fish, node-repl, zsh-vanilla, and zsh-omz also correctly accept the text as search input.

**Exception -- zsh-vi**: Reverse-i-search did not activate (Ctrl-R doesn't work in vi mode).
**Exception -- zsh-p10k**: Shows `^R` literally followed by the text on a new line.

**Design implication**: If the pane is in search mode, sent text will be used as search input rather than command input. tcb must be aware of modal states.

### Axiom 2.3: Heredoc continuation prompts accept text normally

Bash, zsh variants, and tmux-tpm all accept text sent to a heredoc prompt (`>`/`heredoc>`). Fish doesn't support heredocs (`<<` syntax error). Node/Python REPLs treat it as code.

**Design implication**: send-keys works correctly with continuation prompts in shells that support them.

---

## 3. capture-pane: Reading Pane Content

### Axiom 3.1: capture-pane -p returns plain text with ANSI escapes stripped

`capture-pane -p` strips all ANSI escape sequences. The output is pure text. `capture-pane -p -e` preserves escape sequences (SGR color codes, etc.).

**Observed across all environments**:
- bash, tmux-tpm: 6 SGR escape sequences in prompt (color codes)
- fish: 6 SGR sequences
- zsh-omz: 4 SGR sequences (arrow + directory color)
- vim: 32 SGR sequences (syntax highlighting)
- node-repl, python-repl, running-proc, zsh-vanilla, zsh-vi: 0 escape sequences
- zsh-p10k: 0 sequences at idle (prompt still initializing)

**Design implication**: Use `capture-pane -p` (without `-e`) for text comparison and diff-based output extraction. The stripped output is environment-agnostic and simpler to parse.

### Axiom 3.2: Scrollback is stable in all tested environments at idle

Two captures 500ms apart at idle show **identical content** in all 11 environments, including zsh-p10k (which was expected to show async prompt rewrites but showed stable content in both captures).

**Design implication**: A single capture at idle is reliable. No need for multi-sample voting at idle.

### Axiom 3.3: Content stabilizes within one poll cycle (~50ms) after command completion

The content-stabilization probe (polling every 50ms for 2s after `echo hello`) shows that in **all environments**, content changes only on the first sample and remains stable thereafter. The pattern is consistently: `true;false;false;false;...` (one change, then stable).

**Exception -- zsh-p10k**: Shows async prompt rewrite. The content stabilization probe captured the p10k prompt completing its async gitstatusd fetch: the initial capture shows one prompt, then the final capture shows the full p10k prompt with `[ok]` status.

**Design implication**: After sending a command, poll `capture-pane` and wait for two consecutive identical captures. In most environments, one 50ms poll is sufficient. For p10k, allow for async prompt rewrites (may need 2-3 polls).

### Axiom 3.4: Scrollback capture (-S -500) extends beyond visible area in shell environments

For `seq 1 1000`, shells with scrollback capture 1002+ lines (the 1000 output lines plus the command and prompt). REPLs that can't run `seq` show only a few lines. Vim shows only visible screen content (39 lines).

**Design implication**: Use `-S -500` (or similar) to capture scrollback when looking for command output that may have scrolled off screen. The default scrollback buffer is at least 2000 lines in default tmux config.

### Axiom 3.5: The `clear` command resets capture-pane content

After `clear`, capture-pane shows only the prompt in bash, fish, zsh-vanilla, zsh-vi, zsh-omz, and tmux-tpm. Node-repl and python-repl don't recognize `clear` as a command. zsh-p10k shows only "clear" (prompt not yet redrawn).

**Design implication**: After `clear`, previous output is gone from the visible pane. Scrollback may still contain it with `-S` flag, but the visible pane is reset.

### Axiom 3.6: Resize does not corrupt capture-pane content

After `resize-pane` to 80x24, all environments show the same prompt content as before resize.

**Design implication**: Resizing is safe and does not require re-reading content.

### Axiom 3.7: pane_current_command reflects the running foreground process

During `sleep 5`:
- bash, fish, zsh-vanilla, zsh-vi, zsh-omz, tmux-tpm: `pane_current_command` = `sleep`
- zsh-p10k: `pane_current_command` = `zsh` (p10k doesn't update pane_current_command?)
- node-repl, python-repl: `pane_current_command` = `node`/`python3` (the REPL itself, not the command within)
- running-proc: `pane_current_command` = `cat` (the long-running process)
- vim: `pane_current_command` = `vim`

**Design implication**: `pane_current_command` is a useful signal for detecting command completion. When it returns to the shell name (bash/zsh/fish), the command has finished. However, zsh-p10k always shows `zsh`, making this unreliable there. REPLs always show the REPL process name.

### Axiom 3.8: Prompt detection varies significantly across environments

The prompt appears on the last non-empty line:
- **bash, tmux-tpm**: `probeuser@hostname:~$` (line 1)
- **zsh-vanilla, zsh-vi**: `hostname%` (line 1)
- **zsh-omz**: `➜  ~` (line 1)
- **zsh-p10k**: Empty at idle (line 0) -- the p10k prompt hadn't stabilized yet
- **fish**: `probeuser@hostname ~>` (line 3, after welcome message)
- **node-repl**: `>` (line 3)
- **python-repl**: `>>>` (line 3)
- **running-proc**: Empty (line 0)
- **vim**: Status bar on line 40 (`0,0-1  All`)

**Design implication**: Prompt detection cannot rely on a fixed pattern. The `pane_current_command` field is a better proxy for "is this a shell prompt" than trying to regex-match prompt text.

---

## 4. pipe-pane: Raw Terminal Stream

### Axiom 4.1: pipe-pane produces zero output for idle panes

All environments produce 0 bytes from pipe-pane on an idle pane, **except zsh-p10k** which produces 216 bytes (the async prompt rendering sequence).

**Design implication**: pipe-pane only captures new terminal output. It does not replay existing screen content.

### Axiom 4.2: pipe-pane captures the raw terminal byte stream including all escape sequences

For `echo hello` in bash, pipe-pane captures:
```
echo hello\r\n\x1b[?2004l\rhello\r\n\x1b[?2004h\x1b[01;32mprobeuser@...\x1b[00m:\x1b[01;34m~\x1b[00m$
```

This includes:
- The command echo (typed input)
- `\r\n` line endings (not `\n`)
- Bracketed paste mode sequences (`\x1b[?2004l` / `\x1b[?2004h`)
- Full color escape sequences in the prompt
- All cursor movement and formatting escapes

**Design implication**: pipe-pane output requires significant parsing to extract clean text. It's a raw VT100 stream, not clean output. Parsing it is fragile and environment-dependent.

### Axiom 4.3: pipe-pane captures BOTH input (typed text) and output

When sending `hello` without Enter:
- **All environments** show `hello` in pipe-pane output.
- **vim**: Does NOT show `hello` (vim redraws the screen via cursor movement commands, so the input is embedded in redraw sequences).

**Design implication**: pipe-pane captures the terminal's echo of typed keystrokes, not just command output. This makes it harder to distinguish what was typed from what was produced.

### Axiom 4.4: pipe-pane start/stop has no visible side effects

Starting and stopping pipe-pane does not change the pane display in **any environment** (all diffs are empty).

**Exception -- zsh-p10k**: Shows a diff between "during" and "after" because p10k's async prompt completes during the test window, not because of pipe-pane itself.

**Design implication**: pipe-pane can be freely started and stopped without disturbing the user's terminal.

### Axiom 4.5: pipe-pane output is available before capture-pane stabilizes

Timing data shows pipe-pane output is captured synchronously with the terminal stream. The `ts_after_stable` timestamps show stabilization within 50-120ms of send in all environments. pipe-pane data is available as soon as the output is written to the terminal.

**Design implication**: pipe-pane is a low-latency capture mechanism, but the data requires more post-processing than capture-pane.

---

## 5. tmux Configuration Effects

### Axiom 5.1: escape-time affects how ESC bytes in send-keys -l are interpreted

With `escape-time=0`, ESC bytes are treated as literal ESC and passed through faster. With `escape-time=500`, tmux waits 500ms to see if the ESC is the start of a multi-byte sequence.

Observed behavior sending `ESC[31mtest ESC[0m` via `send-keys -l`:
- **escape-time=0**: In node-repl, the ESC sequences are consumed as color codes and only `test` appears. In bash/zsh, it shows `mtestm` (the color codes get partially consumed).
- **escape-time=500**: Same behavior -- both values show `mtestm` in bash. The `send-keys -l` flag means tmux doesn't interpret the keys, but the terminal emulator still processes the ESC bytes.
- **zsh-vi**: With escape-time=0 and =500, the ESC enters vi normal mode and the result is unpredictable.
- **fish**: With escape-time=0, shows `[31mtest[0m` literally. With escape-time=500, also shows literal notation.

**Design implication**: `escape-time` does not change the fundamental problem that ESC bytes in `send-keys -l` are consumed by the terminal. It primarily affects tmux's own key binding disambiguation, not `send-keys -l` literal delivery.

### Axiom 5.2: allow-passthrough does not help with send-keys -l

The DCS passthrough sequence (`ESC P tmux; ESC ESC[31mtest ESC \`) sent via `send-keys -l`:
- Is mangled in all environments regardless of `allow-passthrough` setting.
- In bash, the sequence is consumed/stripped and only the prompt remains.
- In zsh, the `ESC P` triggers various error messages about unknown commands.
- The passthrough mechanism is for programs that write to stdout, not for send-keys injection.

**Design implication**: DCS passthrough is not a viable mechanism for sending structured data through send-keys.

### Axiom 5.3: default-terminal setting does not affect capture-pane text output

Comparing `screen-256color` vs `tmux-256color` for `default-terminal`:
- Plain `capture-pane -p` text output is identical between the two settings.
- `capture-pane -p -e` escape output is identical between the two settings.
- The setting affects what terminfo capabilities are advertised to programs, but not how tmux captures the pane.

**Design implication**: tcb does not need to vary its behavior based on `default-terminal`.

### Axiom 5.4: set-clipboard/OSC 52 sequences are consumed by tmux, not visible in capture-pane

OSC 52 clipboard sequences (`ESC ] 52;c;base64 ESC \`) sent via `send-keys -l` are partially consumed by tmux. In shells, the `ESC ]` is consumed and the remaining text (`52;c;dGVzdA==`) is executed as a command. The clipboard data is not visible in capture-pane.

**Design implication**: OSC 52 is not useful for send-keys-based data injection.

---

## 6. Cross-Cutting Design Axioms

### Axiom 6.1: The only universally reliable send-keys payload is printable ASCII

Based on all probes: printable ASCII (0x20-0x7E) sent via `send-keys -l` arrives intact in all environments. Everything else -- escape sequences, non-printing chars, Unicode, control chars -- has environment-specific failure modes.

### Axiom 6.2: capture-pane -p (plain text, no escapes) is the most portable read mechanism

- Produces clean, diffable text across all environments
- Strips all ANSI formatting automatically
- Trailing whitespace may vary, but content is stable

### Axiom 6.3: Diff-based output extraction is the reliable pattern

To extract command output:
1. Capture pane content before sending command
2. Send command via `send-keys -l` + `send-keys Enter`
3. Wait for content to stabilize (poll until two captures match, typically 50-100ms)
4. Capture pane content after
5. Diff before vs after to extract the new output

This works across all shell environments. The prompt line format varies, but the diff always shows exactly what changed.

### Axiom 6.4: There is no reliable invisible marker/delimiter strategy

Every attempt to use non-visible characters as sentinels fails:
- ANSI escapes: consumed by terminal
- Non-printing Unicode (ZWSP, ZWJ): stripped by most shells
- PUA characters: displayed as `?` or `<ffffffff>` in zsh
- BEL (0x07): consumed as bell
- Control characters: interpreted as commands

**The sentinel-free, diff-based approach is the only universal strategy.**

### Axiom 6.5: vim and raw-mode processes are fundamentally different

vim (and by extension, any full-screen/raw-mode application) interprets `send-keys` input as application-specific commands, not line-editor input. The `h` in `hello` is a cursor-left command. The `e` in `echo` moves to end of word.

**Design implication**: tcb should detect `pane_current_command` and refuse to send commands to vim, less, man, or other full-screen applications. Alternatively, tcb could enter insert mode first, but this is fragile.

### Axiom 6.6: zsh-p10k is the most problematic environment for capture timing

p10k's async prompt rendering means:
- The prompt may not be visible immediately after shell startup
- `pane_current_command` stays as `zsh` during command execution (doesn't change to the child process name consistently)
- pipe-pane produces output at idle due to async prompt updates
- Content stabilization may require waiting for the async git status check to complete

**Design implication**: tcb should use content-stabilization polling (not `pane_current_command`) as the primary completion detection mechanism, which naturally handles p10k's async rewrites.

### Axiom 6.7: zsh line editor (ZLE) corrupts multi-byte Unicode in some configurations

zsh-vanilla, zsh-vi, and zsh-omz all show `<ffffffff>` or `????` for emoji, CJK, and sometimes combining characters when sent via send-keys -l. This is a ZLE rendering issue -- the characters may be correct in the underlying buffer but display incorrectly.

**Design implication**: Do not rely on Unicode characters in text sent to zsh prompts. Stick to ASCII for any markers or structured data. (This is subsumed by Axiom 6.1, but worth calling out specifically for zsh.)
