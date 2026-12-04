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
| [The demo](02-the-demo.md): the guided flight, lighting modes, upscaling, frame generation, weather | Written |
| [Using Tarn in your own program](03-using-the-library.md): scenes, models, landscapes, settings | Written |
| [Performance and troubleshooting](04-performance-and-troubleshooting.md) | Written |

What the renderer does and does not do yet is in the
[plan](../PLAN.md) and in [As built](../design/11-as-built.md).

## Conventions used in this guide

- Commands are for PowerShell and are run from the repository root.
- `cargo xtask <command>` is Tarn's build tool. `cargo xtask help` lists its
  commands.
- Names like `r.clouds.steps` are console variables; see
  [Console variables and logging](01-cvars-and-logging.md).
