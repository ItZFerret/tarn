# The Tarn guide

This is the user-facing guide: how to build Tarn, use it and tune it. It grows
with the renderer; each milestone in the [plan](../PLAN.md) adds the chapters
for what it delivers.

For *why* things are built the way they are, read the
[design pages](../design/00-overview.md). For the API reference, run
`cargo xtask doc --open`.

## Chapters

| Chapter | Status |
| --- | --- |
| [Getting started](00-getting-started.md) | Written (M0) |
| [Console variables and logging](01-cvars-and-logging.md) | Written (M0) |
| Rendering your first scene | Arrives with M2 |
| Upscaling and display settings | Arrives with M3 |
| Lighting modes: hybrid, path traced, reference | Arrives with M4–M5, M9 |
| Sky, weather and clouds | Arrives with M6 |
| Generating terrain | Arrives with M7 |
| Ocean, rivers and lakes | Arrives with M8 |
| Frame generation | Arrives with M10 |
| Performance tuning and troubleshooting | Arrives with M11 |

## Conventions used in this guide

- Commands are for PowerShell and are run from the repository root.
- `cargo xtask <command>` is Tarn's build tool. `cargo xtask help` lists its
  commands.
- Names like `r.clouds.steps` are console variables; see
  [Console variables and logging](01-cvars-and-logging.md).
