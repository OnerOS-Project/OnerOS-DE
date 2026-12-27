---
name: measure-resources
description: Measure CPU and memory of OnerOS DE components, especially idle cost, and find unnecessary wakeups. Use before making any performance claim, when comparing implementations or dependencies, or when a component may be polling or redrawing while idle.
---

# Measuring resources

AGENTS.md section 3 requires measurements in place of performance claims.

1. Build with `--release`. Debug numbers say nothing about the product.
2. Start the component through `oneros-nested` and let it settle for about 10 seconds.
3. Call `measure` with `seconds: 30`, sending no input meanwhile. Repeat three times and report the median and the range.
4. Measure separately: idle, during interaction, and after an animation ends. The last must return to the idle figure.

`measure` cannot see CPU below its `cpu_resolution_percent`, so report 0 as "below X%", not as zero. Memory is PSS, which shares library pages between processes; do not compare it with RSS figures from elsewhere.

CPU time hides short wakeups. If an idle component should be asleep, confirm it with `timeout 10 strace -f -c -p <pid>`: a quiet event loop makes almost no calls. Attach only to processes started in the nested session.

## Report

Commit or build, profile, target triple, machine CPU, backend, resolution, scenario, sample length and runs, then the numbers. Measurements from a modern development machine do not show how legacy hardware behaves; say so whenever the result is used for that argument.

There is no agreed resource budget yet. Do not invent a pass threshold; propose one through `decision-record`.
