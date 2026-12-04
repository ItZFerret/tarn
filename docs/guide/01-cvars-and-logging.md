# Console variables and logging

## Console variables

A console variable ("cvar") is a named runtime setting such as
`app.window.width`. Every tunable in Tarn is a cvar, so there is one way to
discover settings, one way to change them, and one place they are documented.

### Finding them

```powershell
cargo xtask run -- --list-cvars
```

prints every cvar with its current value and a one-line description.

### Changing them

| From | How |
| --- | --- |
| The command line | `--set name=value`, repeatable |
| A config file | Lines of `name = value`; `#` starts a comment. Loaded with `CVars::load_str` |
| Code | Through the typed handle returned at registration |
| The viewer console | Arrives with the debug UI in M1 |

Values are checked: setting an integer cvar to `fast`, or naming a cvar that
does not exist, is an error that names the problem. Booleans accept
`true`/`false`, `1`/`0`, `on`/`off` and `yes`/`no`.

### Naming

Lowercase letters, digits and underscores, grouped by dots. The first group is
the subsystem:

| Prefix | Subsystem |
| --- | --- |
| `app.` | The application: window, input |
| `r.` | Rendering |
| `fsr.` | Upscaling and frame generation |

### Adding one in code

```rust
use tarn::prelude::*;

let mut cvars = CVars::new();

// Register once and keep the handle. Reads through it are an array index.
let steps = cvars.register("r.clouds.steps", 64, "Primary ray-march steps for clouds");

let count: i32 = cvars.get(steps);
```

There is no global registry. The application creates a `CVars` and passes it to
the systems that need it.

## Logging

Tarn logs through the `tracing` crate. The viewer prints to the console.

Set the `TARN_LOG` environment variable to control how much is shown:

```powershell
$env:TARN_LOG = "debug"                  # everything at debug and above
$env:TARN_LOG = "info,tarn_rhi=trace"    # info by default, trace for one crate
```

Levels, from quietest to loudest: `error`, `warn`, `info` (the default),
`debug`, `trace`.

## Profiling

CPU profiling uses [Tracy](https://github.com/wolfpld/tracy). It is compiled out
unless the `tracy` feature is enabled:

```powershell
cargo run --package viewer --features tracy
```

Then connect with the Tracy profiler UI. GPU timings per render pass arrive with
the render graph in M2.
