//! The file name an image had when it was added to the board (`ImageData::name`), and the
//! name of the file it becomes when dragged out of the app.

/// Longest stored name, in bytes.
pub const MAX_NAME_BYTES: usize = 255;

/// A stored name is a single, non-blank path component without control characters.
pub fn is_valid(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= MAX_NAME_BYTES
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.chars().any(char::is_control)
}

/// A name from the last component of a path or file name (`/a/b/forest.jpg` → `forest.jpg`).
/// Control characters are dropped, surrounding whitespace trimmed, and long names truncated.
pub fn from_path_component(raw: &str) -> Option<String> {
    let last = raw.rsplit('/').next().unwrap_or(raw);
    let cleaned: String = last.chars().filter(|c| !c.is_control()).collect();
    let name = truncate(cleaned.trim());
    is_valid(&name).then_some(name)
}

/// Shorten `name` to at most `MAX_NAME_BYTES`, keeping its extension if it has a short one.
fn truncate(name: &str) -> String {
    if name.len() <= MAX_NAME_BYTES {
        return name.to_owned();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i <= 16 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let mut end = MAX_NAME_BYTES - ext.len();
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ext}", &stem[..end])
}

/// A name from a URL's last path segment, percent-decoded, without query or fragment.
/// `data:` URLs and URLs without a usable segment have none.
pub fn from_url(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "file"
    ) {
        return None;
    }
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    // The part after the host; a URL with no path has no name.
    let (_, path) = rest.split_once('/')?;
    let segment = path.rsplit('/').next().unwrap_or(path);
    from_path_component(&percent_decode(segment))
}

/// Decode `%XX` escapes (as UTF-8, lossily); malformed escapes are kept as they are.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The file name for an image dragged out of the app.
///
/// - `ext` is the real format of the bytes (`format::sniff_extension`), so a mislabeled
///   name gets the right extension (`jpeg`/`jpg` and `tif`/`tiff` count as the same).
/// - Without a name, the asset hash is used.
/// - `edited` (crop/rotate/flip/grayscale applied): `<stem> (edited).png`.
pub fn drag_file_name(name: Option<&str>, hash: &str, ext: &str, edited: bool) -> String {
    let name = name.filter(|n| is_valid(n));
    let (stem, own_ext) = match name {
        Some(n) => match n.rfind('.') {
            Some(i) if i > 0 => (&n[..i], Some(&n[i + 1..])),
            _ => (n, None),
        },
        None => (hash, None),
    };
    if edited {
        return format!("{stem} (edited).png");
    }
    match own_ext {
        Some(e) if same_format(e, ext) => format!("{stem}.{e}"),
        _ => format!("{stem}.{ext}"),
    }
}

/// Whether extension `a` names the format `b` (case-insensitive, with common aliases).
fn same_format(a: &str, b: &str) -> bool {
    let canon = |e: &str| match e.to_ascii_lowercase().as_str() {
        "jpeg" | "jpe" => "jpg".to_owned(),
        "tif" => "tiff".to_owned(),
        other => other.to_owned(),
    };
    canon(a) == canon(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_names() {
        assert!(is_valid("forest.jpg"));
        assert!(is_valid("my picture (2).png"));
        assert!(is_valid("ümlaut.webp"));
        assert!(!is_valid(""));
        assert!(!is_valid("   "));
        assert!(!is_valid("."));
        assert!(!is_valid(".."));
        assert!(!is_valid("a/b.png"));
        assert!(!is_valid("a\nb.png"));
        assert!(!is_valid("a\0b.png"));
        assert!(!is_valid(&"x".repeat(MAX_NAME_BYTES + 1)));
        assert!(is_valid(&"x".repeat(MAX_NAME_BYTES)));
    }

    #[test]
    fn names_from_paths() {
        assert_eq!(
            from_path_component("/home/u/Pictures/forest.jpg").as_deref(),
            Some("forest.jpg")
        );
        assert_eq!(
            from_path_component("forest.jpg").as_deref(),
            Some("forest.jpg")
        );
        assert_eq!(
            from_path_component("  spaced.png  ").as_deref(),
            Some("spaced.png")
        );
        assert_eq!(
            from_path_component("bad\nname.png").as_deref(),
            Some("badname.png")
        );
        assert_eq!(from_path_component("/dir/"), None);
        assert_eq!(from_path_component(""), None);
        assert_eq!(from_path_component(".."), None);
    }

    #[test]
    fn long_names_are_truncated_on_a_char_boundary() {
        let long = format!("{}.png", "ä".repeat(200));
        let name = from_path_component(&long).expect("a name");
        assert!(name.len() <= MAX_NAME_BYTES);
        assert!(is_valid(&name));
        assert!(name.ends_with(".png"), "keeps the extension: {name}");
    }

    #[test]
    fn names_from_urls() {
        assert_eq!(
            from_url("https://example.com/img/forest%20view.jpg?w=800#top").as_deref(),
            Some("forest view.jpg")
        );
        assert_eq!(
            from_url("file:///home/u/a%C3%A4.png").as_deref(),
            Some("aä.png")
        );
        assert_eq!(from_url("https://example.com/"), None);
        assert_eq!(from_url("https://example.com"), None);
        assert_eq!(from_url("data:image/png;base64,AAAA"), None);
        assert_eq!(
            from_url("https://example.com/a%2Fb.png").as_deref(),
            Some("b.png")
        );
        // Invalid percent escapes are kept literally.
        assert_eq!(
            from_url("https://e.com/100%.png").as_deref(),
            Some("100%.png")
        );
    }

    #[test]
    fn drag_file_names() {
        let h = "abc123";
        assert_eq!(
            drag_file_name(Some("forest.jpg"), h, "jpg", false),
            "forest.jpg"
        );
        assert_eq!(
            drag_file_name(Some("forest.jpeg"), h, "jpg", false),
            "forest.jpeg"
        );
        assert_eq!(
            drag_file_name(Some("forest.JPG"), h, "jpg", false),
            "forest.JPG"
        );
        assert_eq!(
            drag_file_name(Some("scan.tif"), h, "tiff", false),
            "scan.tif"
        );
        // Mislabeled: the real format wins.
        assert_eq!(
            drag_file_name(Some("forest.png"), h, "webp", false),
            "forest.webp"
        );
        assert_eq!(drag_file_name(Some("noext"), h, "png", false), "noext.png");
        assert_eq!(drag_file_name(None, h, "png", false), "abc123.png");
        assert_eq!(
            drag_file_name(Some("forest.jpg"), h, "png", true),
            "forest (edited).png"
        );
        assert_eq!(drag_file_name(None, h, "png", true), "abc123 (edited).png");
        // A dot-file keeps its whole name as the stem.
        assert_eq!(
            drag_file_name(Some(".hidden"), h, "png", false),
            ".hidden.png"
        );
        // An invalid stored name falls back to the hash.
        assert_eq!(
            drag_file_name(Some("a/b.png"), h, "png", false),
            "abc123.png"
        );
    }
}
