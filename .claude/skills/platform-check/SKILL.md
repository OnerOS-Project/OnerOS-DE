---
name: platform-check
description: Check a Rust crate, C library or build target against OnerOS DE platform rules (x86_64, ARM64, x86, ARMHF, legacy CPUs, no C++, licence). Use before adding or upgrading any dependency, choosing a toolkit or renderer, or claiming that a target is supported.
---

# Platform and dependency check

Target priorities are in `OnerOS-DE-docs/docs/BUILD-AND-PLATFORMS.md`. A successful compile is not evidence that the desktop runs on a target.

## For a dependency

Establish each point from the actual source, `Cargo.toml`, or official documentation, looked up now and not recalled:

1. **Need:** what it replaces, and the cost of writing the needed part ourselves.
2. **Licence**, including transitive dependencies. The project's native licence is not recorded in the docs; raise it if the choice depends on it.
3. **C++:** look for `cc::Build` with `.cpp(true)`, `cxx`, `cmake`, or bundled C++ sources in the tree. Agreed decision D-002 rules out C++ in the project; a dependency that pulls it in goes to the user.
4. **Architectures:** 32-bit support, 64-bit atomics, and assembly or SIMD. SIMD must have runtime detection or a scalar fallback.
5. **Graphics floor:** the minimum GL, GLES or Vulkan version, and whether software rendering works.
6. **Weight:** `cargo tree -e normal | wc -l` and release binary size, before and after.
7. **Health:** last release, minimum Rust version, open advisories.

## For a target

- Baseline matters: Rust's `i686-*` targets assume SSE2, so they exclude CPUs older than the Pentium 4. "Pentium support" must name the CPU.
- Check the triple, C compiler, linker, sysroot and libc together. Let the toolchain choose the linker.
- Record what BUILD-AND-PLATFORMS.md section 6 lists: versions, native or cross, hardware or emulator, backend, known gaps.

## Result

One table with the columns requirement, finding, evidence (link or command), then a verdict: use, use with conditions, or reject. Mark anything not checked as **unverified**.
