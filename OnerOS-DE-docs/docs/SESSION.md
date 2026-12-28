# Session Manager

`oneros-session` starts the desktop components, restarts them after failures and stops them in order. This describes what is implemented.

## Command line

```sh
oneros-session [--log-dir DIR] FILE   # run the session described by FILE
oneros-session --check FILE           # only validate FILE
```

| Exit code | Meaning |
|---|---|
| 0 | Ended normally: a critical component finished, or a stop signal arrived |
| 1 | A critical component failed for good, or an internal error |
| 2 | Wrong arguments or an invalid session file |

There is no default path for the session file. Installed, `oneros-start` names it; see [INSTALLATION.md](INSTALLATION.md).

## Session file

```ini
# Comments take a whole line.
[wm]
exec = oneros-wm --option
critical = true

[panel]
exec = oneros-panel
```

| Setting | Default | Meaning |
|---|---|---|
| `exec` | required | Program and arguments, split at spaces. No shell, quotes or variables |
| `critical` | `false` | The session ends when this component is gone for good |
| `restart` | `true` | Start it again after a failure |

Names use `a-z`, `0-9` and `-`. At least one component must be critical. Any unknown setting or malformed line rejects the whole file before anything starts.

## Behaviour

- **Start:** in file order, without waiting for a component to be ready.
- **Failure** is a non-zero exit, death by signal, or a program that cannot be started. Restart delays are 0.1, 0.2, 0.4, 0.8 and 1.6 seconds. A sixth failure within 60 seconds means giving up: an ordinary component stays off, a critical one ends the session.
- **Exit code 0** is never a failure. An ordinary component stays off; a critical one ends the session, which is how a window manager logs the user out.
- **Stop** on SIGTERM, SIGINT or SIGHUP: ordinary components first, then critical ones. Each stage gets SIGTERM and 3 seconds before SIGKILL. A second signal kills at once.
- **Refresh** on SIGUSR1: every component with `restart` is asked to end and started again at once, and those that were given up get another chance. One that has not ended after a second is killed. Applications and components without `restart` are left alone. During a stop it means nothing.
- **Idle:** no timers and no wakeups.
- **Logs:** with `--log-dir`, each component writes to `NAME.log`, readable only by the user; the previous session's file becomes `NAME.log.old`. The session writes its own messages to `oneros-session.log` as well. Our components write local date and time before each message (`oneros_core::note!`). Components get the directory in `ONEROS_LOG_DIR`, where the [log viewer](APPLICATIONS.md) finds it. Otherwise components share the session's output. Log size is not limited.

## Process groups

Each component runs in its own process group. Stopping it signals the whole group, and helpers still there when the component exits during a stop are killed. Use `exec` in wrapper scripts, or the real program gets no time to finish.

After a crash, helpers are left alone, so that applications started by a panel survive it. Components that launch applications should put them in their own process group, as `oneros-panel` does, or those applications receive the stop signal too.

Every component gets the process id of the session manager in `ONEROS_SESSION_PID`. A direct child may send it SIGTERM to log out, and SIGUSR1 to restart the shell.

## When the shell hangs

"Odśwież sesję" in the menu of the desktop and in Finder sends SIGUSR1. Ctrl+Alt+Shift+End does the same through `oneros-rescue`, a small process that listens to raw key events of XInput 2.1, which arrive even while another program holds the keyboard. `make test-run` stops window manager and panel completely and checks that the shortcut replaces both while a terminal stays open. Applications that fill the screen are minimized then, because one of them may be what does not let go; a window that no window manager controls, as some old games have, stays. It does nothing behind the lock screen, and cannot help when the X server itself hangs. The process keeps nothing of what is typed; it wakes up for every key.

## Asking for a password

`oneros-agent` is the authentication agent of polkit: programs such as `udisksctl` ask through it when something needs a password. The process that waits on the system bus draws nothing. For each request, one at a time, it starts itself again with a window, and only that short-lived process sees the password. It hands it to polkit's own helper, through `/run/polkit/agent-helper.socket` or the older setuid program, which checks it with PAM and tells polkit. The password is overwritten afterwards, never moves in memory, and the process allows neither core files nor debuggers of the same user.

- The window shows the message of polkit, the program that asks and the name of the action. If several users could confirm, "Zmień" goes to the next one. After three wrong passwords it gives up.
- Requests are taken only from the owner of the name `org.freedesktop.PolicyKit1`. When polkit starts again, the agent registers again.
- It needs `XDG_SESSION_ID` from logind. Without it, without polkit, or if another agent is there already, it ends with a message and is not started again.
- In a nested session it ends at once, because the desktop around it has its own. `oneros-agent --preview` shows the window with a pretended request; the password is `oneros`.
- For tests, `ONEROS_AGENT_TEST` names the socket of a pretended helper and moves the agent to the session bus. It counts only in nested sessions.

Tried with stand-ins for polkit and its helper on a private bus, never with the real ones. A window that opens while a password is typed still takes the keyboard.

## Known gaps

- No readiness: a Wayland compositor must create its socket before its clients start, so Wayland sessions need this first.
- A lost display looks like a crash: the window manager is retried for about 3 seconds before the session ends with code 1.
- No control interface or IPC. It listens to logind for coming sleep, to lock the screen first; see [LOCK-SCREEN.md](LOCK-SCREEN.md).
- If the session manager itself is killed with SIGKILL, components keep running until the display server ends.
