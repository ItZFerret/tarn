//! Console variables ("cvars"): named, typed, documented runtime settings.
//!
//! A cvar is a value with a dotted name such as `r.clouds.steps`, a default and a
//! help string. Code that owns a setting registers it once and keeps a small
//! typed [`CVar`] handle for fast reads. Everything else (the viewer's console, a
//! config file, a command-line flag) refers to it by name.
//!
//! # How it works
//!
//! [`CVars`] is a plain registry object. There is no global: the application
//! creates one and passes it to whoever needs it, so tests can have as many as
//! they like.
//!
//! ```
//! use tarn_core::cvar::CVars;
//!
//! let mut cvars = CVars::new();
//!
//! // The owner registers the variable and keeps the handle.
//! let steps = cvars.register("r.clouds.steps", 64_i32, "Primary ray-march steps for clouds");
//! assert_eq!(cvars.get(steps), 64);
//!
//! // Anyone can change it by name, for example from a console.
//! cvars.set_from_str("r.clouds.steps", "96").unwrap();
//! assert_eq!(cvars.get(steps), 96);
//!
//! // Mistakes are reported, not ignored.
//! assert!(cvars.set_from_str("r.clouds.steps", "lots").is_err());
//! assert!(cvars.set_from_str("r.clouds.stpes", "96").is_err());
//! ```
//!
//! # Naming
//!
//! Names are lowercase ASCII letters, digits and underscores, separated into
//! groups by dots. By convention the first group is the subsystem: `r.` for
//! rendering, `app.` for the application, `fsr.` for upscaling and frame
//! generation.

use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

use crate::{Error, Result};

/// The value held by a cvar. Every cvar has exactly one of these kinds for its
/// whole life.
#[derive(Clone, Debug, PartialEq)]
pub enum CVarValue {
    /// `true` or `false`.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A real number. Always finite.
    Float(f64),
    /// Free-form text.
    Text(String),
}

impl CVarValue {
    /// A short name for the kind of value, used in error messages: `"bool"`,
    /// `"int"`, `"float"` or `"text"`.
    pub fn kind(&self) -> &'static str {
        match self {
            CVarValue::Bool(_) => "bool",
            CVarValue::Int(_) => "int",
            CVarValue::Float(_) => "float",
            CVarValue::Text(_) => "text",
        }
    }

    /// Parses `text` into a value of the same kind as `self`.
    fn parse_same_kind(&self, text: &str) -> Option<CVarValue> {
        let text = text.trim();
        match self {
            CVarValue::Bool(_) => match text.to_ascii_lowercase().as_str() {
                "true" | "1" | "on" | "yes" => Some(CVarValue::Bool(true)),
                "false" | "0" | "off" | "no" => Some(CVarValue::Bool(false)),
                _ => None,
            },
            CVarValue::Int(_) => text.parse().ok().map(CVarValue::Int),
            CVarValue::Float(_) => text
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(CVarValue::Float),
            CVarValue::Text(_) => Some(CVarValue::Text(text.to_owned())),
        }
    }
}

impl fmt::Display for CVarValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CVarValue::Bool(v) => write!(f, "{v}"),
            CVarValue::Int(v) => write!(f, "{v}"),
            CVarValue::Float(v) => write!(f, "{v}"),
            CVarValue::Text(v) => f.write_str(v),
        }
    }
}

/// A Rust type that can be stored in a cvar.
///
/// Implemented for `bool`, `i32`, `i64`, `f32`, `f64` and `String`. Narrow types
/// are stored widened (`i32` as [`CVarValue::Int`], `f32` as
/// [`CVarValue::Float`]) and saturate when read back.
pub trait CVarType: Clone {
    /// Converts the value into its stored form.
    fn into_value(self) -> CVarValue;
    /// Reads the value back, or returns `None` if `value` is a different kind.
    fn from_value(value: &CVarValue) -> Option<Self>;
}

impl CVarType for bool {
    fn into_value(self) -> CVarValue {
        CVarValue::Bool(self)
    }
    fn from_value(value: &CVarValue) -> Option<Self> {
        match value {
            CVarValue::Bool(v) => Some(*v),
            _ => None,
        }
    }
}

impl CVarType for i64 {
    fn into_value(self) -> CVarValue {
        CVarValue::Int(self)
    }
    fn from_value(value: &CVarValue) -> Option<Self> {
        match value {
            CVarValue::Int(v) => Some(*v),
            _ => None,
        }
    }
}

impl CVarType for i32 {
    fn into_value(self) -> CVarValue {
        CVarValue::Int(i64::from(self))
    }
    fn from_value(value: &CVarValue) -> Option<Self> {
        match value {
            CVarValue::Int(v) => Some((*v).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32),
            _ => None,
        }
    }
}

impl CVarType for f64 {
    fn into_value(self) -> CVarValue {
        CVarValue::Float(self)
    }
    fn from_value(value: &CVarValue) -> Option<Self> {
        match value {
            CVarValue::Float(v) => Some(*v),
            _ => None,
        }
    }
}

impl CVarType for f32 {
    fn into_value(self) -> CVarValue {
        CVarValue::Float(f64::from(self))
    }
    fn from_value(value: &CVarValue) -> Option<Self> {
        match value {
            CVarValue::Float(v) => Some(*v as f32),
            _ => None,
        }
    }
}

impl CVarType for String {
    fn into_value(self) -> CVarValue {
        CVarValue::Text(self)
    }
    fn from_value(value: &CVarValue) -> Option<Self> {
        match value {
            CVarValue::Text(v) => Some(v.clone()),
            _ => None,
        }
    }
}

/// A typed handle to a registered cvar. Cheap to copy; reading through it is an
/// array index, not a name lookup.
///
/// A handle is only meaningful with the [`CVars`] registry that created it.
pub struct CVar<T> {
    index: u32,
    marker: PhantomData<fn() -> T>,
}

impl<T> Clone for CVar<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for CVar<T> {}
impl<T> fmt::Debug for CVar<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CVar({})", self.index)
    }
}

/// Everything known about one cvar. Obtained from [`CVars::find`] or
/// [`CVars::iter`].
#[derive(Clone, Debug)]
pub struct CVarInfo {
    name: &'static str,
    help: &'static str,
    default: CVarValue,
    value: CVarValue,
}

impl CVarInfo {
    /// The dotted name, for example `r.clouds.steps`.
    pub fn name(&self) -> &'static str {
        self.name
    }
    /// The one-line description given at registration.
    pub fn help(&self) -> &'static str {
        self.help
    }
    /// The value the cvar had when it was registered.
    pub fn default(&self) -> &CVarValue {
        &self.default
    }
    /// The current value.
    pub fn value(&self) -> &CVarValue {
        &self.value
    }
    /// Whether the current value differs from the default.
    pub fn is_modified(&self) -> bool {
        self.value != self.default
    }
}

/// A registry of console variables. See the [module documentation](self).
#[derive(Debug, Default)]
pub struct CVars {
    entries: Vec<CVarInfo>,
    by_name: BTreeMap<&'static str, u32>,
}

impl CVars {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a new cvar and returns its handle.
    ///
    /// # Panics
    ///
    /// Panics if `name` is already registered or is not a valid cvar name (see
    /// the [naming rules](self#naming)). Both are programming errors, caught the
    /// first time the code runs.
    pub fn register<T: CVarType>(
        &mut self,
        name: &'static str,
        default: T,
        help: &'static str,
    ) -> CVar<T> {
        assert!(is_valid_name(name), "invalid cvar name {name:?}");
        assert!(
            !self.by_name.contains_key(name),
            "cvar {name:?} registered twice"
        );

        let default = default.into_value();
        let index = u32::try_from(self.entries.len()).expect("too many cvars");
        self.entries.push(CVarInfo {
            name,
            help,
            value: default.clone(),
            default,
        });
        self.by_name.insert(name, index);
        CVar {
            index,
            marker: PhantomData,
        }
    }

    /// Reads a cvar.
    ///
    /// # Panics
    ///
    /// Panics if `var` came from a different registry.
    pub fn get<T: CVarType>(&self, var: CVar<T>) -> T {
        self.entries
            .get(var.index as usize)
            .and_then(|entry| T::from_value(&entry.value))
            .expect("cvar handle used with a registry that did not create it")
    }

    /// Sets a cvar through its handle.
    ///
    /// # Panics
    ///
    /// Panics if `var` came from a different registry.
    pub fn set<T: CVarType>(&mut self, var: CVar<T>, value: T) {
        let entry = self
            .entries
            .get_mut(var.index as usize)
            .expect("cvar handle used with a registry that did not create it");
        let value = value.into_value();
        assert_eq!(
            value.kind(),
            entry.value.kind(),
            "cvar handle used with the wrong registry"
        );
        entry.value = value;
    }

    /// Sets a cvar by name from text, as typed in a console or config file.
    ///
    /// Booleans accept `true`/`false`, `1`/`0`, `on`/`off` and `yes`/`no`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Config`] if no cvar has that name or the text cannot be
    /// read as the cvar's kind of value. The cvar is left unchanged.
    pub fn set_from_str(&mut self, name: &str, text: &str) -> Result<()> {
        let entry = self.entry_mut(name)?;
        let value = entry.value.parse_same_kind(text).ok_or_else(|| {
            Error::Config(format!(
                "cannot set cvar `{name}` to `{}`: expected {}",
                text.trim(),
                entry.value.kind()
            ))
        })?;
        entry.value = value;
        Ok(())
    }

    /// Restores a cvar to the value it was registered with.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Config`] if no cvar has that name.
    pub fn reset(&mut self, name: &str) -> Result<()> {
        let entry = self.entry_mut(name)?;
        entry.value = entry.default.clone();
        Ok(())
    }

    /// Applies a block of `name = value` lines, such as the contents of a config
    /// file. Blank lines and lines starting with `#` are ignored.
    ///
    /// Returns the number of cvars that were set.
    ///
    /// # Errors
    ///
    /// Stops at the first bad line and returns [`Error::Config`] naming the line
    /// number. Lines before it have already been applied.
    pub fn load_str(&mut self, text: &str) -> Result<usize> {
        let mut applied = 0;
        for (number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (name, value) = line.split_once('=').ok_or_else(|| {
                Error::Config(format!("line {}: expected `name = value`", number + 1))
            })?;
            self.set_from_str(name.trim(), value)
                .map_err(|error| Error::Config(format!("line {}: {error}", number + 1)))?;
            applied += 1;
        }
        Ok(applied)
    }

    /// Looks up a cvar by name.
    pub fn find(&self, name: &str) -> Option<&CVarInfo> {
        self.by_name
            .get(name)
            .map(|&index| &self.entries[index as usize])
    }

    /// Iterates over all cvars in alphabetical order.
    pub fn iter(&self) -> impl Iterator<Item = &CVarInfo> {
        self.by_name
            .values()
            .map(|&index| &self.entries[index as usize])
    }

    /// The number of registered cvars.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no cvars are registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn entry_mut(&mut self, name: &str) -> Result<&mut CVarInfo> {
        match self.by_name.get(name) {
            Some(&index) => Ok(&mut self.entries[index as usize]),
            None => Err(Error::Config(format!("unknown cvar `{name}`"))),
        }
    }
}

/// Checks the [naming rules](self#naming): dot-separated groups of lowercase
/// ASCII letters, digits and underscores, none of them empty.
fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.split('.').all(|group| {
            !group.is_empty()
                && group
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_round_trip() {
        let mut cvars = CVars::new();
        let flag = cvars.register("a.flag", true, "");
        let count = cvars.register("a.count", 3_i32, "");
        let big = cvars.register("a.big", 1_i64 << 40, "");
        let scale = cvars.register("a.scale", 0.5_f32, "");
        let name = cvars.register("a.name", String::from("x"), "");

        assert!(cvars.get(flag));
        assert_eq!(cvars.get(count), 3);
        assert_eq!(cvars.get(big), 1 << 40);
        assert_eq!(cvars.get(scale), 0.5);
        assert_eq!(cvars.get(name), "x");

        cvars.set(count, 9);
        cvars.set(name, String::from("y"));
        assert_eq!(cvars.get(count), 9);
        assert_eq!(cvars.get(name), "y");
        assert_eq!(cvars.len(), 5);
    }

    #[test]
    fn set_from_str_parses_each_kind() {
        let mut cvars = CVars::new();
        let flag = cvars.register("flag", false, "");
        let count = cvars.register("count", 0_i32, "");
        let scale = cvars.register("scale", 0.0_f64, "");
        let name = cvars.register("name", String::new(), "");

        for (text, expected) in [("on", true), ("0", false), ("TRUE", true), ("no", false)] {
            cvars.set_from_str("flag", text).unwrap();
            assert_eq!(cvars.get(flag), expected, "{text}");
        }
        cvars.set_from_str("count", " -12 ").unwrap();
        cvars.set_from_str("scale", "1.25").unwrap();
        cvars.set_from_str("name", " hello world ").unwrap();
        assert_eq!(cvars.get(count), -12);
        assert_eq!(cvars.get(scale), 1.25);
        assert_eq!(cvars.get(name), "hello world");
    }

    #[test]
    fn bad_input_is_rejected_and_leaves_value_alone() {
        let mut cvars = CVars::new();
        let count = cvars.register("count", 7_i32, "");
        let scale = cvars.register("scale", 1.0_f32, "");

        assert!(cvars.set_from_str("count", "1.5").is_err());
        assert!(cvars.set_from_str("scale", "inf").is_err());
        assert!(cvars.set_from_str("scale", "NaN").is_err());
        assert!(cvars.set_from_str("missing", "1").is_err());
        assert_eq!(cvars.get(count), 7);
        assert_eq!(cvars.get(scale), 1.0);
    }

    #[test]
    fn narrow_types_saturate() {
        let mut cvars = CVars::new();
        let count = cvars.register("count", 0_i32, "");
        cvars.set_from_str("count", "99999999999").unwrap();
        assert_eq!(cvars.get(count), i32::MAX);
    }

    #[test]
    fn reset_and_modified() {
        let mut cvars = CVars::new();
        cvars.register("count", 7_i32, "how many");
        cvars.set_from_str("count", "8").unwrap();
        assert!(cvars.find("count").unwrap().is_modified());
        cvars.reset("count").unwrap();
        let info = cvars.find("count").unwrap();
        assert!(!info.is_modified());
        assert_eq!(info.help(), "how many");
        assert_eq!(info.value().to_string(), "7");
    }

    #[test]
    fn load_str_applies_lines_and_reports_line_numbers() {
        let mut cvars = CVars::new();
        let a = cvars.register("a", 0_i32, "");
        let b = cvars.register("b", false, "");

        let applied = cvars.load_str("# comment\n\na = 4\n  b=on  \n").unwrap();
        assert_eq!(applied, 2);
        assert_eq!(cvars.get(a), 4);
        assert!(cvars.get(b));

        let error = cvars
            .load_str("a = 5\nb = maybe\n")
            .unwrap_err()
            .to_string();
        assert!(error.contains("line 2"), "{error}");
        assert_eq!(cvars.get(a), 5, "lines before the error are applied");

        let error = cvars.load_str("just words").unwrap_err().to_string();
        assert!(error.contains("line 1"), "{error}");
    }

    #[test]
    fn iter_is_alphabetical() {
        let mut cvars = CVars::new();
        cvars.register("r.b", 0_i32, "");
        cvars.register("app.z", 0_i32, "");
        cvars.register("r.a", 0_i32, "");
        let names: Vec<_> = cvars.iter().map(CVarInfo::name).collect();
        assert_eq!(names, ["app.z", "r.a", "r.b"]);
    }

    #[test]
    fn name_rules() {
        for good in ["a", "r.clouds.steps", "fsr.quality_mode", "x2.y"] {
            assert!(is_valid_name(good), "{good}");
        }
        for bad in ["", ".", "a.", ".a", "a..b", "A.b", "a b", "a-b"] {
            assert!(!is_valid_name(bad), "{bad}");
        }
    }

    #[test]
    #[should_panic(expected = "registered twice")]
    fn duplicate_names_panic() {
        let mut cvars = CVars::new();
        cvars.register("a", 0_i32, "");
        cvars.register("a", 0_i32, "");
    }

    #[test]
    #[should_panic(expected = "did not create it")]
    fn foreign_handle_panics() {
        let mut one = CVars::new();
        let two = CVars::new();
        let var = one.register("a", 0_i32, "");
        two.get(var);
    }
}
