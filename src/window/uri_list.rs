//! Lists of files as desktops pass them between apps, when copied and when
//! dragged.

#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

// ========================================================================
// Functions
// ========================================================================

/// The files `text` names as a `text/uri-list`: one `file://` URI a line,
/// percent-escaped, lines starting with `#` and other schemes left out.
pub(crate) fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let rest = line.strip_prefix("file://")?;
            // An empty host or `localhost` is this machine; others are not
            // files here.
            let path = match rest.strip_prefix("localhost") {
                Some(path) => path,
                None if rest.starts_with('/') => rest,
                None => return None,
            };
            path_of(&percent_decode(path))
        })
        .collect()
}

/// `files` as a `text/uri-list`, one line each, those given from the current
/// folder on named whole.
#[cfg(target_os = "linux")]
pub(crate) fn format_uri_list(files: &[PathBuf]) -> String {
    let mut list = String::new();
    for file in files {
        let whole = std::path::absolute(file);
        let path = whole.as_deref().unwrap_or(file);
        list.push_str("file://");
        for &byte in path.as_os_str().as_bytes() {
            match byte {
                b'/' | b'-' | b'.' | b'_' | b'~' => list.push(byte.into()),
                byte if byte.is_ascii_alphanumeric() => list.push(byte.into()),
                byte => list.push_str(&format!("%{byte:02X}")),
            }
        }
        list.push_str("\r\n");
    }
    list
}

/// `text` with each `%XX` escape turned back into its byte.
fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = (bytes[index] == b'%')
            .then(|| bytes.get(index + 1..index + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match escaped {
            Some(byte) => {
                decoded.push(byte);
                index += 3;
            }
            None => {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
    }
    decoded
}

/// The path of a URI's decoded `bytes`: as they are on Unix, which allows
/// any bytes; as UTF-8 elsewhere, `/C:/x` read as `C:/x`.
fn path_of(bytes: &[u8]) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Some(Path::new(std::ffi::OsStr::from_bytes(bytes)).to_path_buf())
    }
    #[cfg(not(unix))]
    {
        let text = std::str::from_utf8(bytes).ok()?;
        let text = match text.as_bytes().get(2) {
            Some(b':') => &text[1..],
            Some(_) | None => text,
        };
        Some(Path::new(text).to_path_buf())
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_uri_list_names_local_files_with_escapes_and_skips_the_rest() {
        let list = "# copied by a file manager\r\nfile:///home/me/My%20Notes.txt\r\n\
                    file://localhost/tmp/caf%C3%A9.md\r\nhttps://example.org/x\r\n\
                    file://other-host/x\r\nfile:///tmp/100%25\r\n";
        assert_eq!(
            parse_uri_list(list),
            [
                PathBuf::from("/home/me/My Notes.txt"),
                PathBuf::from("/tmp/café.md"),
                PathBuf::from("/tmp/100%"),
            ]
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn test_a_list_of_files_names_them_whole_and_reads_back() {
        let odd = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/a b#%25\xff.txt"));
        let list = format_uri_list(&[odd.clone(), "/x/\u{e9}".into()]);
        assert_eq!(
            list,
            "file:///tmp/a%20b%23%2525%FF.txt\r\nfile:///x/%C3%A9\r\n"
        );
        assert_eq!(parse_uri_list(&list), [odd, "/x/\u{e9}".into()]);
        let here = std::env::current_dir().unwrap().join("here");
        assert_eq!(parse_uri_list(&format_uri_list(&["here".into()])), [here]);
    }
}
