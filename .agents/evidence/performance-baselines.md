# Empirical Evidence — Performance Baselines

> **中文摘要**：记录 CI 共享执行环境下的性能基线观测方式与回归阈值。因共享 runner 波动较大，性能耗时仅作观测指标而非硬门禁；正确性始终为硬断言。

- **Applies to:** `macos-26` GitHub Actions arm64 runner (`Tests/Mac7ZipTests/PerformanceBenchmarkTests.swift`)
- **Policy:** Correctness assertions are hard gates; wall-time measurements are advisory and recorded in CI logs. A **> 2× slowdown** warrants investigation.

| Scenario | Entries | Metric | Baseline status |
| --- | --- | --- | --- |
| Sort by size | 100,000 | wall time | Recorded in CI logs |
| Filter + sort (archive-style listing) | 100,000 | wall time | Recorded in CI logs |
| Directory listing parse (`7zz -slt`) | fixture | wall time | Recorded in CI logs |

- **Re-verify when:** replacing `LibArchiveReader` / `SevenZipOutputParser` with `mac7zip-core` (Phase 1–2 of [Proposal 0001](../proposals/0001-rust-core-hybrid-architecture.md)), changing `FileListView` snapshot diffing, or upgrading CI runner hardware.
