# OnerOS DE — Agent and Contributor Instructions

These instructions apply to AI coding agents and human contributors working in this repository.

## 1. Read before changing code

Before making changes:
1. Read the root `README.md`.
2. Read the relevant documents in `docs/specs/`.
3. Check `docs/specs/DECISIONS.md` for agreed decisions and open questions.
4. Inspect the existing code and tests before proposing a new architecture.

Do not assume a planned feature is already implemented.

## 2. Project constraints

- The project is a native Linux desktop environment, not a web application.
- Rust is the primary language.
- C is permitted for necessary system integration or existing libraries.
- Do not introduce C++.
- Cargo manages Rust builds and dependencies.
- GNU Make orchestrates project-level build and developer tasks.
- Use the target toolchain's linker; do not hard-code one linker path for every architecture.
- Wayland and X11 are both project targets from the beginning.
- Floating windows are the default; tiling is optional.
- The default desktop layout is a top panel and dock.
- Very old and low-resource hardware is a core design consideration.
- Older Pentium compatibility is a future goal, not an initial-release guarantee.
- Major components should be separate processes only when the isolation benefit justifies runtime and memory overhead.

## 3. Performance requirements

- Avoid unnecessary background services, polling and rendering.
- Prefer event-driven updates.
- Avoid continuous rendering when the desktop is idle.
- Stop animation work when transitions complete.
- Keep blur, transparency and other expensive effects optional.
- Preserve essential functionality when effects and hardware acceleration are unavailable.
- Measure CPU and memory use instead of making unsupported performance claims.

## 4. Backend discipline

- Keep backend-specific code isolated.
- Do not assume Wayland and X11 have identical capabilities or security semantics.
- Do not leak backend-specific types into shared application or shell logic without a clear reason.
- Use appropriate native APIs and conventions for each backend.
- Build the Wayland compositor on Smithay (D-004) and the X11 window manager on `x11rb` (D-016). Rendering without OpenGL must always work.

## 5. Process and IPC discipline

- Define clear responsibilities for each process.
- Avoid splitting trivial features into separate processes.
- Handle IPC disconnects, malformed messages and service restarts.
- Avoid unbounded automatic restart loops.
- Do not let a non-critical UI component failure unnecessarily terminate the entire session.
- Document IPC contracts and compatibility expectations.

## 6. Development workflow — P0

The normal development loop must run OnerOS DE in a nested window or equivalent isolated development session. Do not require the developer to log out of the host desktop.

- Keep test state separate from host user state.
- Never kill or reconfigure the host compositor as a normal test step.
- Make host-level or destructive operations explicit and opt-in.
- Provide useful logs and fast restart behavior.
- Document limitations where nested behavior differs from a real session.

## 7. Code quality and dependencies

- Prefer small, well-defined modules and interfaces.
- Keep unsafe Rust and FFI boundaries minimal and documented.
- Validate external input and configuration.
- Handle errors explicitly; do not silently discard failures.
- Avoid adding dependencies without explaining why they are needed, their license and their platform support.
- Check dependency support for x86, x86_64, ARM64 and ARMHF before claiming compatibility.
- Avoid relying on CPU features that are not guaranteed by the target baseline.

## 8. Testing and verification

For each change:
- Run relevant formatting, linting and tests available in the repository.
- Add tests for new behavior and failure paths.
- State clearly which commands were run and which were not.
- Do not claim a build or test passed unless it was actually executed.
- For platform-specific work, state the target triple and whether testing was native, cross-compiled or emulated.
- Consider low-memory, no-acceleration and reduced-motion configurations.

## 9. Documentation and decision updates

- Keep documentation in sync with implementation.
- Distinguish **Agreed**, **Planned**, **Candidate**, **Future goal** and **Open**.
- Update `docs/specs/DECISIONS.md` when a significant architectural decision changes.
- Do not present roadmap items as implemented.
- Prefer concise, technically precise documentation.

## 10. Change scope and safety

- Avoid unrelated refactors.
- Preserve existing user changes.
- Do not rewrite project history or force-push unless explicitly requested.
- Do not add secrets, tokens, private keys or personal data.
- Explain breaking changes and migration steps.
- If a requirement is ambiguous and affects architecture, ask before making an irreversible choice.
