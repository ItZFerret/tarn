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
  --help                   Show this message

Keys:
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
                args.next()
                    .ok_or_else(|| Error::Config(format!("`{arg}` needs {what}")))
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
                "--set" => {
                    let text = value("`name=value`")?;
                    let (name, value) = text.split_once('=').ok_or_else(|| {
                        Error::Config(format!("`--set {text}`: expected `name=value`"))
                    })?;
                    options
                        .cvar_overrides
                        .push((name.trim().to_owned(), value.trim().to_owned()));
                }
                other => {
                    return Err(Error::Config(format!(
                        "unknown option `{other}`; try `--help`"
                    )));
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
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should be rejected");
        }
    }
}
