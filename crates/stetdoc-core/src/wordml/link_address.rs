//! The forms of a link's address (decision 0032).
//!
//! A link's address is written as Word writes one: a web address or another URI as given; an absolute path to a file as a
//! `file:` URI; a relative path as a relative reference, with forward slashes. In a path, a space and the other characters
//! a URI cannot hold as they are become `%` escapes; characters beyond ASCII stay as they are, as Word leaves them.
//!
//! Two addresses of files are the same address when they are equal once escapes are decoded, back and forward slashes are
//! taken as the same, a `file:` prefix is dropped and a drive letter's case is ignored. Two web addresses (any scheme but
//! `file:`) are the same when they are equal once the scheme's case is ignored and the escapes of characters that are not
//! delimiters are decoded: `%23` is not `#`, which starts a fragment, and a backslash is not a slash.

/// The characters a path cannot hold as they are in a URI reference: those RFC 3986 excludes, and `#`, `?` and `%`, which
/// would be read as the start of a fragment, a query or an escape.
fn escaped(c: char) -> bool {
    c.is_ascii_control()
        || matches!(
            c,
            ' ' | '"' | '#' | '<' | '>' | '?' | '[' | ']' | '^' | '`' | '{' | '|' | '}'
        )
}

/// The bytes whose escape a web address keeps: the delimiters of RFC 3986 and `%`, since decoding one changes what the
/// address means.
fn reserved(b: u8) -> bool {
    matches!(
        b,
        b':' | b'/'
            | b'?'
            | b'#'
            | b'['
            | b']'
            | b'@'
            | b'!'
            | b'$'
            | b'&'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b';'
            | b'='
            | b'%'
    )
}

/// True when `s` starts with a URI scheme of two or more characters and a colon: `https:`, `mailto:`, `file:`. One letter
/// and a colon is a drive.
fn has_scheme(s: &str) -> bool {
    let Some(colon) = s.find(':') else {
        return false;
    };
    let scheme = s.get(..colon).unwrap_or_default();
    scheme.len() >= 2
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// `s` without the prefix `prefix`, in any case, or `None`.
fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len())
        .filter(|p| p.eq_ignore_ascii_case(prefix))
        .and_then(|_| s.get(prefix.len()..))
}

/// True for an address with a scheme other than `file:`.
fn is_web(s: &str) -> bool {
    has_scheme(s) && strip_prefix_ci(s, "file:").is_none()
}

/// True when `s` starts with a drive letter, a colon and a slash: `C:\` or `C:/`.
fn has_drive(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(
        (chars.next(), chars.next(), chars.next()),
        (Some(d), Some(':'), Some('\\' | '/')) if d.is_ascii_alphabetic()
    )
}

/// A path with forward slashes and the characters a URI cannot hold escaped. A `%` already followed by two hex digits is
/// kept as an escape, so that an address given escaped is not escaped twice.
fn path_reference(path: &str) -> String {
    let chars: Vec<char> = path.chars().collect();
    let mut out = String::with_capacity(path.len());
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '\\' => out.push('/'),
            '%' => {
                let hex = |k: usize| chars.get(i + k).is_some_and(char::is_ascii_hexdigit);
                if hex(1) && hex(2) {
                    out.push('%');
                } else {
                    out.push_str("%25");
                }
            }
            c if escaped(c) => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// The address a link writes for `given`. A URI with a scheme (`https://...`, `mailto:...`, `file:...`) is kept as given. An
/// absolute path, `C:\...`, `\\server\share\...` or `/...`, becomes a `file:` URI. Anything else is a relative path, from the
/// folder of the document, and becomes a relative reference. Surrounding white space is dropped.
pub fn link_address(given: &str) -> String {
    let given = given.trim();
    if has_scheme(given) {
        return given.to_string();
    }
    if has_drive(given) {
        return format!("file:///{}", path_reference(given));
    }
    if let Some(unc) = given
        .strip_prefix("\\\\")
        .or_else(|| given.strip_prefix("//"))
    {
        return format!("file://{}", path_reference(unc));
    }
    if given.starts_with('/') {
        return format!("file://{}", path_reference(given));
    }
    path_reference(given)
}

/// `s` with each `%` escape of two hex digits decoded, but for an escape of a byte `keep` holds, which stays an escape in
/// upper case. Bytes that do not form UTF-8 are kept as their escapes.
fn decoded(s: &str, keep: impl Fn(u8) -> bool) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = |k: usize| {
            bytes
                .get(i + k)
                .and_then(|h| char::from(*h).to_digit(16))
                .and_then(|d| u8::try_from(d).ok())
        };
        match (b, hex(1), hex(2)) {
            (b'%', Some(hi), Some(lo)) => {
                let byte = hi * 16 + lo;
                if keep(byte) {
                    out.extend_from_slice(format!("%{byte:02X}").as_bytes());
                } else {
                    out.push(byte);
                }
                i += 3;
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// The form two addresses of files are compared in: decoded, with forward slashes, no `file:` prefix and a lower-case drive
/// letter. `file:///C:/a` is `C:/a`, `file:///home/a` is `/home/a` and `file://server/a` is `//server/a`.
fn comparable(address: &str) -> String {
    let mut s = decoded(address.trim(), |_| false).replace('\\', "/");
    if let Some(rest) = strip_prefix_ci(&s, "file:") {
        s = match rest.strip_prefix("//") {
            Some(after) => match after.strip_prefix('/') {
                Some(path) if has_drive(path) => path.to_string(),
                Some(path) => format!("/{path}"),
                None => format!("//{after}"),
            },
            None => rest.to_string(),
        };
    }
    if has_drive(&s) {
        let mut chars = s.chars();
        if let Some(d) = chars.next() {
            s = format!("{}{}", d.to_ascii_lowercase(), chars.as_str());
        }
    }
    s
}

/// The form two web addresses are compared in: the scheme in lower case, and the escapes of bytes that are not delimiters
/// decoded.
fn web_form(address: &str) -> String {
    let s = decoded(address.trim(), reserved);
    match s.split_once(':') {
        Some((scheme, rest)) => format!("{}:{rest}", scheme.to_ascii_lowercase()),
        None => s,
    }
}

/// True when two addresses name the same place. Two addresses of files are the same when they are equal once `%` escapes
/// are decoded, back and forward slashes taken as the same, a `file:` prefix dropped and a drive letter's case ignored:
/// `file:///C:\a%20b.docx` and `C:/a b.docx` are the same address, and a relative and an absolute path to the same file are
/// not. Two web addresses are the same when they are equal once the scheme's case is ignored and the escapes of bytes that
/// are not delimiters are decoded. A web address is never the same as a path.
pub fn same_link_address(a: &str, b: &str) -> bool {
    match (is_web(a.trim()), is_web(b.trim())) {
        (true, true) => web_form(a) == web_form(b),
        (false, false) => comparable(a) == comparable(b),
        _ => false,
    }
}

/// The file a `file:` URI, an absolute path or a relative reference names, with escapes decoded and the platform's
/// separators: the path to check for a file. `None` for an address with another scheme.
pub fn link_file_path(address: &str) -> Option<String> {
    let s = address.trim();
    if is_web(s) {
        return None;
    }
    let path = comparable(s);
    Some(if std::path::MAIN_SEPARATOR == '\\' {
        path.replace('/', "\\")
    } else {
        path
    })
}

#[cfg(test)]
mod tests {
    use super::{link_address, link_file_path, same_link_address};
    use std::path::MAIN_SEPARATOR;

    #[test]
    fn a_web_address_is_kept_as_given() {
        assert_eq!(
            link_address(" https://example.com/a b "),
            "https://example.com/a b"
        );
        assert_eq!(link_address("mailto:a@example.com"), "mailto:a@example.com");
    }

    #[test]
    fn an_absolute_path_becomes_a_file_uri() {
        assert_eq!(
            link_address(r"C:\Work\Drafts\request (draft 2).docx"),
            "file:///C:/Work/Drafts/request%20(draft%202).docx"
        );
        assert_eq!(
            link_address(r"\\server\share\a b.docx"),
            "file://server/share/a%20b.docx"
        );
        assert_eq!(
            link_address("/home/a/b c.docx"),
            "file:///home/a/b%20c.docx"
        );
    }

    #[test]
    fn a_relative_path_becomes_a_relative_reference() {
        assert_eq!(
            link_address(r"..\06 Work product\Drafts\a #1.docx"),
            "../06%20Work%20product/Drafts/a%20%231.docx"
        );
        assert_eq!(link_address("Drafts/a%20b.docx"), "Drafts/a%20b.docx");
        assert_eq!(link_address("100% done.docx"), "100%25%20done.docx");
        assert_eq!(link_address("Résumé.docx"), "Résumé.docx");
    }

    #[test]
    fn the_same_address_in_two_forms_matches() {
        assert!(same_link_address(
            r"file:///C:\Work\Drafts\request%20(draft%202).docx",
            "c:/Work/Drafts/request (draft 2).docx"
        ));
        assert!(same_link_address(
            "file:///C:/Work/a%20b.docx",
            r"C:\Work\a b.docx"
        ));
        assert!(!same_link_address(
            "Drafts/a.docx",
            r"C:\Work\Drafts\a.docx"
        ));
        assert!(!same_link_address(
            "file:///C:/Work/A.docx",
            "C:/Work/B.docx"
        ));
        assert!(same_link_address(
            r"\\server\share\a.docx",
            "file://server/share/a.docx"
        ));
    }

    #[test]
    fn an_absolute_path_without_a_drive_keeps_its_root() {
        assert!(same_link_address(
            &link_address("/home/a/b c.docx"),
            "/home/a/b c.docx"
        ));
        assert!(!same_link_address("file:///home/a.docx", "home/a.docx"));
        assert_eq!(
            link_file_path("file:///home/a.docx").unwrap_or_default(),
            format!("{MAIN_SEPARATOR}home{MAIN_SEPARATOR}a.docx")
        );
    }

    #[test]
    fn a_web_address_keeps_its_delimiters() {
        assert!(!same_link_address(
            "https://example.com/a%23b",
            "https://example.com/a#b"
        ));
        assert!(!same_link_address(
            r"https://example.com/a\b",
            "https://example.com/a/b"
        ));
        assert!(same_link_address(
            "https://example.com/a%20b",
            "HTTPS://example.com/a b"
        ));
        assert!(same_link_address(
            "https://example.com/a%2fb",
            "https://example.com/a%2Fb"
        ));
        assert!(!same_link_address("https://example.com/a", "example.com/a"));
    }

    #[test]
    fn a_file_address_gives_its_path() {
        assert_eq!(link_file_path("https://example.com"), None);
        let p = link_file_path("file:///C:/Work/a%20b.docx").unwrap_or_default();
        assert!(p.ends_with("a b.docx"), "{p}");
        let r = link_file_path("Drafts/a%20b.docx").unwrap_or_default();
        assert!(r.starts_with("Drafts"), "{r}");
    }
}
