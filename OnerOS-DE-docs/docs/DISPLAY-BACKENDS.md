# Display Backend Comparison

Research and prototypes from 2026-12-27 for open questions 1 and 2 in [DECISIONS.md](DECISIONS.md). The recommendations are **proposals**; nothing here is Agreed.

## 1. What separates the options

- **Rendering without a GPU.** Core requirement for legacy hardware.
- **Nested development without a GPU or DRI3** (D-014, P0). Automated tests run in Xvfb.
- **Rust, C where needed, no C++** (D-001, D-002).
- **Crash isolation.** On X11 the window manager is a client, so applications can survive its crash. On Wayland the compositor is the display server, and its crash normally ends every application.

## 2. X11

| Option | For | Against |
|---|---|---|
| **A. Own window manager with `x11rb`** | Full control of behaviour; 6 crates in total; no C libraries; restartable | We implement ICCCM and EWMH ourselves |
| B. Reuse Openbox | Works today; 5.2 MB | C code we do not control; OnerOS behaviour limited to its configuration; differs from our Wayland side |
| C. Build on `penrose` | Less code | Tiling-oriented; last release May 2025; small user base |
| D. No X11 session, only Xwayland | Half the work | Contradicts D-003 |

**Recommendation: A**, without a compositing manager by default. The X server draws opaque windows directly, which is the cheapest path on old hardware.

X11 is in maintenance, not dead: X.Org Server 26.1 was released in December 2026, five years after 21.1. KDE Plasma 6.8 drops its X11 session, while Xfce keeps X11 for the foreseeable future.

## 3. Wayland

| Option | For | Against |
|---|---|---|
| **A. Smithay** | Rust; MIT; used by COSMIC, niri and Xfce's xfwl4; Pixman renderer and dumb-buffer output for real screens | No ready-made nested mode without OpenGL ES (W1 adds one); 86 crates; API still breaks between releases; we write more ourselves |
| B. wlroots from Rust | Mature; MIT; automatic Pixman fallback, also nested | C API breaks each release; the Rust bindings are abandoned (`wlroots` 2019, `wlroots-sys` 2023), so a large unsafe layer would be ours |
| C. Compositor in C on wlroots | Most direct route to a working software path | A core component outside Rust, against the intent of D-001 |
| D. River plus our own window manager | Window manager is a separate, restartable process, as on X11; stable MIT protocol | The compositor is GPL-3.0, written in Zig, and an external project controls it |
| E. Reuse labwc | Works today | Same loss of control as Openbox |

**Recommendation: A.** It depended on prototype W1, which passed; see section 6.

River's idea is worth keeping whichever library is used: moving window policy out of the compositor would let that part crash and restart without closing applications. It costs a process and a round trip, so it needs its own measurement.

## 4. Sharing code between backends

Share pure logic only: placement rules, workspaces, focus order, configuration. Keep event handling and window objects separate. Xfce tried to serve both systems from the existing xfwm4 code and abandoned it, partly because X11 details could not be hidden behind generic interfaces and partly because some X11 concepts have no Wayland equivalent.

## 5. Measurements

Nested in Xvfb at 1024x768, no GPU, x86_64, 8-second samples, one run each. The X server is excluded, so the X11 and Wayland rows are **not** directly comparable: a Wayland compositor also does the display server's job.

| Program | Rendering | Idle memory (PSS) | Idle CPU |
|---|---|---|---|
| Openbox 3.6.1 | X server | 5.2 MB | below 0.12% |
| labwc 0.20.2 (wlroots 0.20.3) | Pixman | 9.5 MB | below 0.12% |
| Smithay `smallvil` sample | OpenGL ES on the CPU | 91 MB | 417% |
| Smithay `smallvil`, no EGL | none | does not start | - |

The `smallvil` CPU figure is caused by the sample, which requests a new frame after every frame; it is not a property of Smithay. Its memory includes Mesa's software OpenGL. Together they show why the OpenGL path must not be the only one.

Verified in Smithay source at `907cdaa`:

- The `winit` backend requires EGL and GLES; the `x11` backend presents only DRI3 dmabufs, with a comment that SHM support could be added.
- `PixmanRenderer` can draw into plain memory and into dumb buffers, and the DRM code accepts dumb buffers. Not run on a real screen.
- 64-bit atomics use `portable-atomic`. Both `x11rb` and a Smithay build with Pixman, DRM, libinput and Xwayland pass `cargo check` for `i686-unknown-linux-gnu`. Not linked or run. ARM was not tried.
- No C++ build dependency was found, and all crate licences are permissive. Licences of the system C libraries were not reviewed.

## 6. Prototype results

Code is in [`prototypes/`](../../prototypes/README.md); `make test-prototypes` repeats the checks (16 for X1, 11 for W1). Same environment as section 5, release builds; repeated runs differed by about 0.1 MB. **Both passed.**

| | X1: window manager on `x11rb` | W1: Smithay with Pixman |
|---|---|---|
| Idle CPU over 10 s | below 0.1% | below 0.1% |
| Idle wakeups in 5 s | 0 | 0 |
| Memory (PSS), idle | 0.7 MB with 2 windows | 5.7 MB empty, 7.1 MB with `foot` |
| Constantly scrolling terminal | not measured | 9.3% of one core |
| Linked C libraries besides libc and libgcc | none | Pixman, xkbcommon |

- **X1:** after `SIGKILL`, both terminals kept running, and the restarted manager took them over with the same position and size.
- **W1:** ran `foot` with EGL disabled and no OpenGL library loaded. A killed client did not affect it. Separately, by hand: resizing, being covered by another window and closing worked with W1 running inside X1.
- **Closing W1 ended `foot`**, as expected on Wayland. Crash recovery there remains unsolved.

The prototypes do far less than Openbox or labwc, so their lower memory use does not show that a finished product would be smaller.

### Still unknown

- Smithay on a real screen through DRM dumb buffers, with libinput and session handling.
- Speed on actual legacy hardware, where 9.3% here will be many times higher.
- Running on x86 32-bit and ARM.
- Whether window policy should be a separate process on Wayland.

## 7. Sources

- [Smithay](https://github.com/Smithay/smithay), [wlroots](https://gitlab.freedesktop.org/wlroots/wlroots), [x11rb](https://github.com/psychon/x11rb), [River](https://codeberg.org/river/river), crates.io metadata
- [Xfwl4 announcement, LWN](https://lwn.net/Articles/1056159/) and the [Xfce Wayland roadmap](https://wiki.xfce.org/releng/wayland_roadmap)
- [X.Org Server 26.1, Linuxiac](https://linuxiac.com/x-org-is-alive-and-just-released-its-first-major-x-server-update-in-five-years/)
- [KDE on Plasma 6.8](https://blogs.kde.org/2025/11/26/going-all-in-on-a-wayland-future/)
