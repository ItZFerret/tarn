//! Command-line options for the viewer.

use std::time::Duration;

use tarn::Error;

/// The text printed by `--help`.
pub(crate) const HELP: &str = "\
Tarn viewer

Usage: viewer [options]

Options:
  --set <name>=<value>     Set a console variable (repeatable)
  --list-cvars             Print all console variables and exit
  --exit-after <seconds>   Close automatically after this long (for automated tests)
  --frames <count>         Close automatically after rendering this many frames
  --screenshot <file.png>  Save the last frame before closing (use with --frames
                           or --exit-after)
  --camera <x,y,z,tx,ty,tz>
                           Start with the camera at x,y,z looking at tx,ty,tz
  --switch-to <scene>@<frame>
                           Switch to another scene after this many frames, as
                           the panel's scene list does (for automated tests;
                           repeatable)
  --debug-layer            Enable the Direct3D debug layer (default in debug builds)
  --no-debug-layer         Disable the Direct3D debug layer
  --help                   Show this message

Keys:
  T                        Take over the camera / hand it back to the guided flight
  W A S D, Q E             Move, down / up
  Right mouse + drag       Look around
  Shift / Ctrl             Move faster / slower
  F1 .. F6                 Final image, albedo, normals, roughness, depth, motion
  F7 F8 F9                 Sun shadow, indirect diffuse, indirect specular
  P                        Lighting: hybrid, path traced, reference
  G                        Pause / resume FSR frame generation (start with
                           --set r.frame_generation=true)
  N                        Toggle the denoiser
  [ ]                      Darker / brighter
  X                        Toggle automatic exposure
  K L                      An hour earlier / later
  M                        A month later (the seasons)
  J                        Next kind of weather
  F12                      Screenshot: a 4K PNG, without the panel, into Pictures\\Tarn
  Esc                      Quit
";

/// Parsed command-line options.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Options {
    /// `--help` was given.
    pub(crate) help: bool,
    /// `--list-cvars` was given.
    pub(crate) list_cvars: bool,
    /// `--exit-after`: close the viewer automatically after this long.
    pub(crate) exit_after: Option<Duration>,
    /// `--frames`: close the viewer after this many frames.
    pub(crate) frames: Option<u64>,
    /// `--screenshot`: where to save the last frame.
    pub(crate) screenshot: Option<std::path::PathBuf>,
    /// `--camera`: starting position and look-at target.
    pub(crate) camera: Option<[f32; 6]>,
    /// `--switch-to`: scenes to switch to, and after how many frames each.
    pub(crate) switch_to: Vec<(String, u64)>,
    /// `--debug-layer` / `--no-debug-layer`, if either was given.
    pub(crate) debug_layer: Option<bool>,
    /// `--set name=value` pairs, in the order given.
    pub(crate) cvar_overrides: Vec<(String, String)>,
}

impl Options {
    /// Parses the arguments after the program name.
    pub(crate) fn parse(args: &[String]) -> Result<Self, Error> {
        let mut options = Options::default();
        let mut args = args.iter();

        while let Some(arg) = args.next() {
            let mut value = |what: &str| {
                args.next().ok_or_else(|| Error::Config(format!("`{arg}` needs {what}")))
            };
            match arg.as_str() {
                "--help" | "-h" => options.help = true,
                "--list-cvars" => options.list_cvars = true,
                "--exit-after" => {
                    let text = value("a number of seconds")?;
                    let seconds = text
                        .parse::<f64>()
                        .ok()
                        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
                        .ok_or_else(|| {
                            Error::Config(format!("`--exit-after {text}`: not a duration"))
                        })?;
                    options.exit_after = Some(Duration::from_secs_f64(seconds));
                }
                "--frames" => {
                    let text = value("a frame count")?;
                    options.frames = Some(text.parse::<u64>().map_err(|_| {
                        Error::Config(format!("`--frames {text}`: not a frame count"))
                    })?);
                }
                "--screenshot" => options.screenshot = Some(value("a file name")?.into()),
                "--camera" => {
                    let text = value("`x,y,z,tx,ty,tz`")?;
                    let numbers: Vec<f32> =
                        text.split(',').filter_map(|part| part.trim().parse().ok()).collect();
                    options.camera = Some(numbers.try_into().map_err(|_| {
                        Error::Config(format!("`--camera {text}`: expected six numbers"))
                    })?);
                }
                "--switch-to" => {
                    let text = value("`scene@frame`")?;
                    let switch = text.split_once('@').and_then(|(scene, frame)| {
                        Some((scene.trim().to_owned(), frame.trim().parse::<u64>().ok()?))
                    });
                    options.switch_to.push(switch.ok_or_else(|| {
                        Error::Config(format!("`--switch-to {text}`: expected `scene@frame`"))
                    })?);
                }
                "--debug-layer" => options.debug_layer = Some(true),
                "--no-debug-layer" => options.debug_layer = Some(false),
                "--set" => {
                    let text = value("`name=value`")?;
                    let (name, value) = text.split_once('=').ok_or_else(|| {
                        Error::Config(format!("`--set {text}`: expected `name=value`"))
                    })?;
                    options.cvar_overrides.push((name.trim().to_owned(), value.trim().to_owned()));
                }
                other => {
                    return Err(Error::Config(format!("unknown option `{other}`; try `--help`")));
                }
            }
        }
        Ok(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, Error> {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        Options::parse(&args)
    }

    #[test]
    fn no_arguments_is_the_default() {
        assert_eq!(parse(&[]).unwrap(), Options::default());
    }

    #[test]
    fn all_options_parse() {
        let options = parse(&[
            "--set",
            "app.window.width=1920",
            "--exit-after",
            "1.5",
            "--set",
            "app.window.title = Hello",
            "--list-cvars",
        ])
        .unwrap();
        assert_eq!(options.exit_after, Some(Duration::from_millis(1500)));
        assert!(options.list_cvars);
        assert_eq!(
            options.cvar_overrides,
            [
                ("app.window.width".to_owned(), "1920".to_owned()),
                ("app.window.title".to_owned(), "Hello".to_owned()),
            ]
        );
        let options = parse(&["--camera", "1, 2, 3, 4.5, -5, 6"]).unwrap();
        assert_eq!(options.camera, Some([1.0, 2.0, 3.0, 4.5, -5.0, 6.0]));
        let options =
            parse(&["--switch-to", "volcanic@120", "--switch-to", "island@240"]).unwrap();
        assert_eq!(
            options.switch_to,
            [("volcanic".to_owned(), 120), ("island".to_owned(), 240)]
        );
    }

    #[test]
    fn mistakes_are_reported() {
        for bad in [
            &["--bogus"][..],
            &["--set"],
            &["--set", "novalue"],
            &["--exit-after"],
            &["--exit-after", "soon"],
            &["--exit-after", "-1"],
            &["--camera", "1,2,3"],
            &["--camera", "1,2,3,a,b,c"],
            &["--switch-to", "volcanic"],
            &["--switch-to", "volcanic@soon"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should be rejected");
        }
    }
}
