# Allow shallow solid overlap

Test a positive penetration tolerance in world metres.

Run `polykeel check --request examples/selection-review/check.json --json`. The two unit boxes overlap by 0.05 m. In a copy set `checks.overlap.tolerance` to 0.04 to see a rejection with `depth_m`.

Zero or absent tolerance retains the original crossing and containment test, including open surfaces. For a positive allowance, intersecting pairs must be closed convex solids. The separating axis test measures the smallest translation needed to separate them, including containment. Equality passes. The check rejects unsupported shapes and workloads over 50 million estimated vertex projections per pair. Use closed convex proxies or the original zero-tolerance test.

[All features](../usage.md) · [Related operation](check.md) · [Examples](../../examples/selection-review/README.md)
