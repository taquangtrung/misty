//! The layering rules of misty's modules, checked on the source: a module
//! may import only from its own layer and the layers below it, only the
//! `winit` backend talks to `winit`, the window layer imports no other, and the base
//! layer imports no GPU, window, or other GUI crate. Tests inside a module
//! may use anything. `unsafe` code stays in the few places that need it,
//! each use with its reason. No icon is written as a character.
//!
//! The layers, lowest first, are the top-level folders of `src`: `base`,
//! `window`, `platform`, `render`, `input`, `app`, `widgets`, `view`, `runtime`; the
//! modules at the top (`lib.rs`, `testing`, `bench.rs`) sit above them all.

use std::fs;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

// ========================================================================
// Constants
// ========================================================================

/// The layers of `src`, lowest first.
const LAYERS: [&str; 9] = [
    "base", "window", "platform", "render", "input", "app", "widgets", "view", "runtime",
];

/// The layer over the window system, which knows nothing of the others, so
/// it can leave the crate.
const WINDOW_LAYER: &str = "window";

/// The one place that may name `winit`, so it can be taken out whole.
const WINIT_PLACE: &str = "window/winit_backend/";

/// The crates the base layer must not import, as their paths are written
/// in code: everything misty depends on for drawing, windows, and input.
const GUI_CRATES: [&str; 10] = [
    "accesskit::",
    "accesskit_winit::",
    "arboard::",
    "glyphon::",
    "image::",
    "pollster::",
    "resvg::",
    "taffy::",
    "wgpu::",
    "winit::",
];

/// Where `unsafe` code may be, as the starts of paths under `src`: the
/// window backends of the systems that need it for nearly every call, and
/// the single files that need it for one.
const UNSAFE_PLACES: [&str; 12] = [
    "platform/appearance/windows.rs",
    "platform/awake/macos.rs",
    "platform/awake/windows.rs",
    "platform/locale/windows.rs",
    "platform/print/macos.rs",
    "platform/print/windows.rs",
    "platform/session/windows.rs",
    "window/macos_backend/",
    "window/turns.rs",
    "window/wayland_backend/window.rs",
    "window/windows_backend/",
    "window/x11_backend/window.rs",
];

/// The characters that stand for an icon in some font: single angle quotes,
/// the multiplication sign, arrows, technical signs, shapes, symbols, and
/// dingbats. Misty draws its icons from SVG documents instead.
const ICON_CHARACTERS: [RangeInclusive<char>; 7] = [
    '\u{d7}'..='\u{d7}',
    '\u{2039}'..='\u{203a}',
    '\u{2190}'..='\u{21ff}',
    '\u{2300}'..='\u{23ff}',
    '\u{25a0}'..='\u{27bf}',
    '\u{2900}'..='\u{297f}',
    '\u{2b00}'..='\u{2bff}',
];

/// The files that write one of [`ICON_CHARACTERS`] as text: a list's
/// bullets, and a size's `width × height`.
const ICON_CHARACTER_PLACES: [&str; 2] = ["view/inspect.rs", "widgets/document/mod.rs"];

/// How many lines above an `unsafe` its `// SAFETY:` comment may start.
const SAFETY_REACH: usize = 8;

/// What opens the tests of a module, after which anything goes.
const TESTS_START: &str = "mod tests {";

// ========================================================================
// Data Structures
// ========================================================================

/// One source file of a crate.
struct Source {
    /// Its module path from the crate root (`widgets`, `list_view`).
    module: Vec<String>,
    /// Its path under `src`, with `/` separators.
    relative: String,
    /// Its code before its tests, comments left out.
    code: String,
    /// All its text, as written.
    text: String,
}

// ========================================================================
// Source Implementations
// ========================================================================

impl Source {
    /// The layer the file sits in, or `None` for a file at the top.
    fn layer(&self) -> Option<usize> {
        let top = self.module.first()?;
        LAYERS.iter().position(|layer| layer == top)
    }

    /// The top-level modules the file's code imports from, by `crate::`
    /// and `super::` paths.
    fn imported_tops(&self) -> Vec<String> {
        let mut tops = Vec::new();
        for (start, _) in self
            .code
            .match_indices("super::")
            .chain(self.code.match_indices("crate::"))
        {
            let before = self.code[..start].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ':') {
                continue;
            }
            let path: Vec<&str> = self.code[start..]
                .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
                .next()
                .unwrap_or_default()
                .split("::")
                .filter(|segment| !segment.is_empty())
                .collect();
            if let Some(top) = absolute_top(&self.module, &path) {
                tops.push(top);
            }
        }
        tops
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The top-level module a path written in `module` lands in, if the path
/// leaves `module`'s own folder for another top-level module.
fn absolute_top(module: &[String], path: &[&str]) -> Option<String> {
    let mut base: Vec<String> = module.to_vec();
    let mut rest = path;
    match rest.first() {
        Some(&"crate") => {
            base.clear();
            rest = &rest[1..];
        }
        Some(&"super") => {
            while rest.first() == Some(&"super") {
                base.pop()?;
                rest = &rest[1..];
            }
        }
        Some(_) | None => return None,
    }
    match base.first() {
        Some(top) => Some(top.clone()),
        None => rest.first().map(|segment| (*segment).to_owned()),
    }
}

/// Every `.rs` file under `dir`, recursively.
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).expect("a readable source folder") {
        let path = entry.expect("a readable entry").path();
        if path.is_dir() {
            files.extend(rust_files(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    files
}

/// The sources of misty's `src` folder.
fn sources() -> Vec<Source> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    rust_files(&src)
        .into_iter()
        .map(|path| {
            let relative = path
                .strip_prefix(&src)
                .expect("under src")
                .to_string_lossy()
                .replace('\\', "/");
            let mut module: Vec<String> = relative
                .trim_end_matches(".rs")
                .split('/')
                .map(str::to_owned)
                .collect();
            if module
                .last()
                .is_some_and(|last| last == "mod" || last == "lib")
            {
                module.pop();
            }
            let text = fs::read_to_string(&path).expect("a readable source");
            let before_tests = text.split(TESTS_START).next().unwrap_or_default();
            let code = before_tests
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            Source {
                module,
                relative,
                code,
                text,
            }
        })
        .collect()
}

/// Whether `line` of code writes one of [`ICON_CHARACTERS`], as itself or
/// as a `\u{..}` escape.
fn writes_icon_character(line: &str) -> bool {
    let escaped = line.split("\\u{").skip(1).filter_map(|rest| {
        let (digits, _) = rest.split_once('}')?;
        char::from_u32(u32::from_str_radix(digits, 16).ok()?)
    });
    line.chars()
        .chain(escaped)
        .any(|c| ICON_CHARACTERS.iter().any(|range| range.contains(&c)))
}

/// Whether `source` names one of `crates` in its code.
fn names_any(source: &Source, crates: &[&str]) -> bool {
    crates.iter().any(|name| {
        source.code.match_indices(name).any(|(start, _)| {
            let before = source.code[..start].chars().next_back();
            !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ':')
        })
    })
}

/// The numbers of the lines of `text` holding `unsafe` code.
fn unsafe_lines(text: &str) -> Vec<usize> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .filter(|(_, line)| {
            line.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(|word| word == "unsafe")
        })
        .map(|(number, _)| number)
        .collect()
}

/// Whether the `unsafe` on line `number` of `text` has its reason above it.
fn has_safety_comment(text: &str, number: usize) -> bool {
    text.lines()
        .take(number)
        .skip(number.saturating_sub(SAFETY_REACH))
        .any(|line| line.trim_start().starts_with("// SAFETY:"))
}

// ========================================================================
// Tests
// ========================================================================

#[test]
fn test_unsafe_code_stays_in_its_places_with_its_reason() {
    let mut violations = Vec::new();
    for source in sources() {
        let is_allowed = UNSAFE_PLACES
            .iter()
            .any(|place| source.relative.starts_with(place));
        for number in unsafe_lines(&source.text) {
            if !is_allowed {
                violations.push(format!(
                    "{}:{}: not a place for it",
                    source.relative,
                    number + 1
                ));
            } else if !has_safety_comment(&source.text, number) {
                violations.push(format!(
                    "{}:{}: no SAFETY comment",
                    source.relative,
                    number + 1
                ));
            }
        }
    }
    assert!(violations.is_empty(), "{violations:#?}");
}

#[test]
fn test_no_module_writes_an_icon_as_a_character() {
    let mut violations = Vec::new();
    for source in sources() {
        if ICON_CHARACTER_PLACES.contains(&source.relative.as_str()) {
            continue;
        }
        for line in source
            .code
            .lines()
            .filter(|line| writes_icon_character(line))
        {
            violations.push(format!("{}: {}", source.relative, line.trim()));
        }
    }
    assert!(violations.is_empty(), "{violations:#?}");
}

#[test]
fn test_no_module_imports_from_a_layer_above_its_own() {
    let mut violations = Vec::new();
    for source in sources() {
        let Some(layer) = source.layer() else {
            continue;
        };
        for top in source.imported_tops() {
            let above = LAYERS
                .iter()
                .position(|candidate| *candidate == top)
                .is_none_or(|imported| imported > layer);
            let is_top_file = ["testing", "bench"].contains(&top.as_str());
            if above && (is_top_file || LAYERS.contains(&top.as_str())) {
                violations.push(format!("{} imports from {top}", source.relative));
            }
        }
    }
    assert!(violations.is_empty(), "{violations:#?}");
}

#[test]
fn test_only_the_winit_backend_names_winit() {
    let violations: Vec<String> = sources()
        .into_iter()
        .filter(|source| !source.relative.starts_with(WINIT_PLACE))
        .filter(|source| source.code.contains("winit::"))
        .map(|source| source.relative)
        .collect();
    assert!(violations.is_empty(), "{violations:#?}");
}

#[test]
fn test_the_window_layer_imports_no_other() {
    let violations: Vec<String> = sources()
        .into_iter()
        .filter(|source| source.module.first().is_some_and(|top| top == WINDOW_LAYER))
        .filter(|source| source.imported_tops().iter().any(|top| top != WINDOW_LAYER))
        .map(|source| source.relative)
        .collect();
    assert!(violations.is_empty(), "{violations:#?}");
}

#[test]
fn test_the_base_layer_imports_no_gui_crate() {
    let violations: Vec<String> = sources()
        .into_iter()
        .filter(|source| source.layer() == Some(0))
        .filter(|source| names_any(source, &GUI_CRATES))
        .map(|source| source.relative)
        .collect();
    assert!(violations.is_empty(), "{violations:#?}");
}
