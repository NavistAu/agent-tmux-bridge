# Guards: Look Before You Touch & Scope / Grants

## Look before you touch

**A write to a pane you have not seen is refused.** Scope decides *which* panes you can reach; this decides whether you have any business acting on one. `send`/`run`/`start`/`submit`/`signal` all check it.

What satisfies it — anything that put the pane's screen in front of you:

- `tb mark <name> --pane <id>` — returns the pane's screen at level 0. Marking is the moment the user points you at a pane, so it shows you what is on it. **`mark` then act needs nothing in between.**
- `tb read <name>` — the explicit way to look.
- `tb run` / `tb send` / `tb watch` — each leaves a recorded baseline, so back-to-back use needs no re-read.

Four refusals, four different remedies. Read which one you got:

| Refusal | Means | Do |
|---|---|---|
| `you have not read pane 'x'` | no observation of it at all | `tb read x` |
| `pane 'x' has changed since you read it` | it moved under you; the delta is in the message | read the delta, then `tb read x` again |
| `pane 'x' is still changing` | a command is running or the screen is drawing | `tb watch x --idle 500`, or `tb await <handle>` |
| `pane 'x' is in tmux copy-mode` (or another mode) | keys would run as tmux mode bindings, not reach the program | ask the user to leave the mode (`q` in the pane), then `tb read x` |

`tb signal` is the one exception to the third: `C-c` is admitted on a moving pane, because a pane that will not stop moving is the reason you are interrupting it. It still refuses the first two — you must know what you are interrupting.

Two things this does **not** do. It does not vouch for your judgment: you can look and still send the wrong thing. And another agent's read does not count as yours — views are tied to the caller's own pane, so if a colleague marked a pane for you, you still have to read it.

**Writes need a codeword.** `--force` lets you *read* an unregistered pane by raw `%N`; it does not let you drive one. Driving requires `tb mark`, and which pane gets marked is the user's call, not yours. If you find yourself reaching for a raw `%N` to send something, ask the user which pane they mean.

## Scope and grants

**Default: the panes in your own window, and nothing else.** The anchor is `$TMUX_PANE` — the pane your own session occupies. Panes sharing that window are reachable; everything else is not, and `tb list` will not enumerate it. If `$TMUX_PANE` is unset (running outside tmux) you have no anchor and reach **no panes at all**.

This bounds reads as much as writes, on purpose: an agent that cannot enumerate a pane cannot fire a command into it by accident. That is not hypothetical — it is why this exists.

A refusal looks like:

```text
pane 'deploy' is outside your window scope
       ask the user to run: tb grant scope session --for 10m
```

**Two things are denied by default, and neither is yours to unlock:**

| Grant | Widens |
|---|---|
| `tb grant scope <window\|session\|server>` | which panes you may reach |
| `tb grant raw-tmux` | raw tmux from shell execution |

**You cannot grant yourself anything.** Running `tb grant scope session --for 10m` grants nothing. It puts a six-character confirmation code in the tmux chrome of **your pane** (the `@tb_grant` pane option, rendered by the user's tmux format) and returns `status=awaiting-confirmation` immediately. You must ask the user to type that code back to you, then run `tb grant --confirm <CODE>`. There is no command that shows you the code — asking is the only route.

- There is no popup and no waiting. The code stays pending for **10 minutes** and shows in your window until the user looks, so tell them to check the window and type the code back. Once granted, denied or expired it disappears; after expiry, request again.
- Every grant needs exactly one bound: `--uses N`, `--for 30m`, or `--until 15:00`.
- A wrong code clears the pending grant outright. No retries — you start over with a fresh request to the user.
- With no attached tmux client there is nowhere to show the code, so the request is refused rather than issued unchallenged.
- `tb grant --status` shows what is currently live. `tb grant --revoke-all` drops everything.

**Do not treat a refusal as a puzzle.** If `tb` or the hook says no, the next move is a sentence to the user, not another spelling of the same command.
