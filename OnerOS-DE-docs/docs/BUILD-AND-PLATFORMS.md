# Build System and Platform Targets

## 1. Build tools

Agreed project tools:

- **Cargo:** Rust compilation and Rust dependency management.
- **GNU Make:** top-level build orchestration and developer commands.
- **Linker:** use the linker selected by the target toolchain, typically `ld` through the compiler driver.
- **C compiler/toolchain:** build required C integrations and native dependencies.

Make should call Cargo and the relevant native build tools; it should not duplicate Cargo's dependency resolution.

## 2. Intended command interface

The following is a proposed interface, not a claim that these targets already exist:

```sh
make
make build
make test
make clean
make run
make build-x86
make build-x86_64
make build-arm64
make build-armhf
```

Only publish targets after their recipes are implemented and tested.

## 3. CPU architecture goals

| Architecture | Priority | Status |
|---|---|---|
| x86_64 | P0 | Initial target goal |
| ARM64 / AArch64 | P0 | Initial target goal |
| x86 32-bit | P1 | Additional target goal |
| ARMHF | P1 | Additional target goal |
| Older Intel Pentium generations | P2 | Future compatibility goal; feasibility unknown |

Priority describes development order, not a permanent exclusion policy.

## 4. Legacy Pentium compatibility

Support for the oldest Pentium processors is desirable if technically feasible, but is not required for the initial release.

Compatibility depends on the exact Pentium generation, compiler target, generated instructions, kernel, libc, graphics stack and third-party dependencies. Do not claim generic "Pentium support" without naming and testing the actual CPU baseline.

Investigate compiler and Rust target support, minimum CPU instruction requirements of critical dependencies, 32-bit userspace availability, graphics driver/display-server requirements, and build flags or dedicated compatibility configurations.

Do not sacrifice stability or supported-platform correctness for an unverified legacy target.

## 5. Cross-compilation

Keep target-specific configuration explicit. Verify the target triple, C compiler, linker, sysroot, libc and dependency availability together. A successful Rust compile alone does not prove that the complete desktop can run on a target.

## 6. Build validation

For each claimed target, record build command and toolchain versions, whether the result was cross-compiled or built natively, runtime hardware or emulator used, tested backend and graphics configuration, and known missing features or dependency limitations.
