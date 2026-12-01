//! Pure helpers for making sense of drag-and-drop / clipboard payloads.
//!
//! Browsers (especially sandboxed Flatpak ones) rarely hand over a usable file.
//! Instead they offer some mix of raw image bytes, URI lists, Firefox's UTF-16
//! `text/x-moz-url`, HTML with an `<img>`, or plain text. These helpers pick the
//! formats to read and extract image locations from the text ones.

use base64::Engine as _;

/// Raw image formats we can decode, in order of preference.
pub const IMAGE_MIMES: &[&str] = &[
    "image/png",
    "image/webp",
    "image/jpeg",
    "image/gif",
    "image/bmp",
    "image/tiff",
];

/// Text formats that may contain an image location, in order of preference.
pub const TEXT_MIMES: &[&str] = &[
    "text/uri-list",
    "text/x-moz-url",
    "text/html",
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
];

/// Where an image can be fetched from.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// `http://` or `https://` URL to download.
    Http(String),
    /// `file://` URI to read locally.
    FileUri(String),
    /// Bytes decoded from a `data:image/...;base64,` URI.
    Data(Vec<u8>),
}

/// The file name an image loaded from `target` had (`ImageData::name`): the last path
/// segment of an `http(s)://` or `file://` URL (percent-decoded; Flatpak portal paths keep
/// the original name there too). `data:` URIs have none.
pub fn target_name(target: &Target) -> Option<String> {
    match target {
        Target::Http(url) | Target::FileUri(url) => shaddowref_core::image_name::from_url(url),
        Target::Data(_) => None,
    }
}

/// The file name of a local path (its last component), if it has a usable one.
pub fn path_name(path: &std::path::Path) -> Option<String> {
    shaddowref_core::image_name::from_path_component(&path.file_name()?.to_string_lossy())
}

/// The preferred raw image format among `offered`, if any.
pub fn pick_image_mime(offered: &[&str]) -> Option<&'static str> {
    IMAGE_MIMES
        .iter()
        .copied()
        .find(|m| offered.iter().any(|o| o.eq_ignore_ascii_case(m)))
}

/// The text formats among `offered`, in our order of preference.
pub fn text_mimes_offered(offered: &[&str]) -> Vec<&'static str> {
    TEXT_MIMES
        .iter()
        .copied()
        .filter(|m| offered.iter().any(|o| o.eq_ignore_ascii_case(m)))
        .collect()
}

/// Decode a text payload. `text/x-moz-url` is UTF-16LE; everything else is treated as UTF-8.
pub fn decode_text(mime: &str, bytes: &[u8]) -> String {
    let utf16 = mime.eq_ignore_ascii_case("text/x-moz-url") || bytes.starts_with(&[0xFF, 0xFE]);
    let text = if utf16 {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    text.trim_start_matches('\u{feff}')
        .trim_end_matches('\0')
        .to_owned()
}

/// Candidate image locations in a decoded text payload, in order, without duplicates.
pub fn extract_urls(mime: &str, text: &str) -> Vec<String> {
    let mime = mime.to_ascii_lowercase();
    let candidates: Vec<String> = match mime.as_str() {
        "text/uri-list" => text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_owned)
            .collect(),
        // Alternating lines: URL, title, URL, title, ...
        "text/x-moz-url" => text
            .lines()
            .step_by(2)
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect(),
        "text/html" => html_img_srcs(text),
        _ => text
            .split_whitespace()
            .filter(|w| looks_like_url(w))
            .map(str::to_owned)
            .collect(),
    };
    let mut seen = std::collections::HashSet::new();
    candidates
        .into_iter()
        .filter(|c| seen.insert(c.clone()))
        .collect()
}

fn looks_like_url(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    ["http://", "https://", "file://", "data:image/"]
        .iter()
        .any(|p| l.starts_with(p))
}

/// `src` attribute values of all `<img>` tags.
fn html_img_srcs(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(i) = lower[pos..].find("<img") {
        let start = pos + i + 4;
        // Must be the whole tag name, e.g. not `<imgfoo`.
        if !lower[start..].starts_with(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>') {
            pos = start;
            continue;
        }
        let (attrs, end) = parse_attrs(&html[start..]);
        if let Some((_, v)) = attrs.into_iter().find(|(k, _)| k == "src") {
            out.push(decode_entities(&v));
        }
        pos = start + end;
    }
    out
}

/// Parse attributes up to the closing `>`. Returns `(lowercase name, value)` pairs
/// and the byte offset just past the tag.
fn parse_attrs(s: &str) -> (Vec<(String, String)>, usize) {
    let b = s.as_bytes();
    let mut i = 0;
    let mut attrs = Vec::new();
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        if i >= b.len() || b[i] == b'>' {
            return (attrs, (i + 1).min(b.len()));
        }
        let name_start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let name = s[name_start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let v_start = i + 1;
                i = v_start;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                value = s[v_start..i].to_owned();
                i = (i + 1).min(b.len());
            } else {
                let v_start = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                value = s[v_start..i].to_owned();
            }
        }
        attrs.push((name, value));
    }
}

fn decode_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Classify a URL into something we can fetch. Unsupported schemes give `None`.
pub fn classify(url: &str) -> Option<Target> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        Some(Target::Http(url.to_owned()))
    } else if url.starts_with("//") {
        Some(Target::Http(format!("https:{url}")))
    } else if lower.starts_with("file://") {
        Some(Target::FileUri(url.to_owned()))
    } else if lower.starts_with("data:") {
        let (meta, data) = url[5..].split_once(',')?;
        let meta = meta.to_ascii_lowercase();
        if !meta.starts_with("image/") || !meta.ends_with(";base64") {
            return None;
        }
        let compact: String = data.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        base64::engine::general_purpose::STANDARD
            .decode(compact)
            .ok()
            .map(Target::Data)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16le(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn names_from_targets_and_paths() {
        let name = |t: Target| target_name(&t);
        assert_eq!(
            name(Target::Http(
                "https://x.org/a/forest%20at%20dusk.jpg?w=200#f".into()
            )),
            Some("forest at dusk.jpg".into())
        );
        assert_eq!(
            name(Target::FileUri("file:///home/u/Pictures/ship.png".into())),
            Some("ship.png".into())
        );
        // A Flatpak document-portal path keeps the original name last.
        assert_eq!(
            name(Target::FileUri(
                "file:///run/user/1000/doc/1a2b3c4d/Concept%20Art.webp".into()
            )),
            Some("Concept Art.webp".into())
        );
        assert_eq!(name(Target::Http("https://x.org/".into())), None);
        assert_eq!(name(Target::Data(vec![1, 2, 3])), None);

        use std::path::Path;
        assert_eq!(
            path_name(Path::new("/a/b/forest.jpg")),
            Some("forest.jpg".into())
        );
        assert_eq!(path_name(Path::new("/")), None);
        assert_eq!(path_name(Path::new("/a/..")), None);
    }

    #[test]
    fn pick_image_mime_prefers_png_and_ignores_case() {
        assert_eq!(
            pick_image_mime(&["image/jpeg", "IMAGE/PNG"]),
            Some("image/png")
        );
        assert_eq!(
            pick_image_mime(&["text/html", "image/jpeg"]),
            Some("image/jpeg")
        );
        assert_eq!(pick_image_mime(&["text/html", "image/svg+xml"]), None);
    }

    #[test]
    fn text_mimes_are_returned_in_preference_order() {
        let offered = [
            "text/plain",
            "text/html",
            "application/x-moz-file-promise",
            "text/x-moz-url",
        ];
        assert_eq!(
            text_mimes_offered(&offered),
            vec!["text/x-moz-url", "text/html", "text/plain"]
        );
    }

    #[test]
    fn decode_moz_url_as_utf16() {
        let bytes = utf16le("https://ex.com/a.png\nA title");
        assert_eq!(
            decode_text("text/x-moz-url", &bytes),
            "https://ex.com/a.png\nA title"
        );
    }

    #[test]
    fn decode_strips_bom_and_trailing_nuls() {
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(utf16le("https://ex.com/a.png"));
        bytes.extend([0, 0]);
        assert_eq!(
            decode_text("text/x-moz-url", &bytes),
            "https://ex.com/a.png"
        );
        assert_eq!(decode_text("text/plain", b"hello\0"), "hello");
    }

    #[test]
    fn decode_utf8_is_lossy_not_failing() {
        assert_eq!(decode_text("text/plain", b"a\xffb"), "a\u{fffd}b");
    }

    #[test]
    fn uri_list_skips_comments_and_blank_lines() {
        let text = "# comment\r\nfile:///tmp/a.png\r\n\r\nhttps://ex.com/b.jpg\r\n";
        assert_eq!(
            extract_urls("text/uri-list", text),
            vec!["file:///tmp/a.png", "https://ex.com/b.jpg"]
        );
    }

    #[test]
    fn moz_url_takes_urls_not_titles() {
        let text = "https://ex.com/a.png\nTitle A\nhttps://ex.com/b.png\nTitle B";
        assert_eq!(
            extract_urls("text/x-moz-url", text),
            vec!["https://ex.com/a.png", "https://ex.com/b.png"]
        );
    }

    #[test]
    fn html_extracts_img_src_with_entities() {
        let html = r#"<meta charset="utf-8"><img alt="x" src="https://ex.com/a.png?w=1&amp;h=2" width=10>"#;
        assert_eq!(
            extract_urls("text/html", html),
            vec!["https://ex.com/a.png?w=1&h=2"]
        );
    }

    #[test]
    fn html_ignores_data_src_and_srcset_and_handles_quotes() {
        let html = r#"<IMG data-src="https://ex.com/lazy.png" srcset="https://ex.com/x2.png 2x" SRC='https://ex.com/real.png'>
                      <img src=https://ex.com/unquoted.png>"#;
        assert_eq!(
            extract_urls("text/html", html),
            vec!["https://ex.com/real.png", "https://ex.com/unquoted.png"]
        );
    }

    #[test]
    fn html_without_img_gives_nothing() {
        assert!(extract_urls("text/html", "<a href=\"https://ex.com\">link</a>").is_empty());
    }

    #[test]
    fn plain_text_finds_urls_among_words() {
        let text = "look at https://ex.com/a.png and file:///tmp/b.png, ok";
        assert_eq!(
            extract_urls("text/plain", text),
            vec!["https://ex.com/a.png", "file:///tmp/b.png,"]
        );
    }

    #[test]
    fn duplicates_are_removed() {
        let text = "https://ex.com/a.png\nhttps://ex.com/a.png";
        assert_eq!(
            extract_urls("text/uri-list", text),
            vec!["https://ex.com/a.png"]
        );
    }

    #[test]
    fn classify_http_and_file() {
        assert_eq!(
            classify("https://ex.com/a.png"),
            Some(Target::Http("https://ex.com/a.png".into()))
        );
        assert_eq!(
            classify("HTTP://ex.com/a.png"),
            Some(Target::Http("HTTP://ex.com/a.png".into()))
        );
        assert_eq!(
            classify("file:///tmp/a%20b.png"),
            Some(Target::FileUri("file:///tmp/a%20b.png".into()))
        );
    }

    #[test]
    fn classify_protocol_relative_as_https() {
        assert_eq!(
            classify("//cdn.ex.com/a.png"),
            Some(Target::Http("https://cdn.ex.com/a.png".into()))
        );
    }

    #[test]
    fn classify_base64_data_uri() {
        assert_eq!(
            classify("data:image/png;base64,aGVsbG8="),
            Some(Target::Data(b"hello".to_vec()))
        );
    }

    #[test]
    fn classify_rejects_unsupported() {
        assert_eq!(classify("data:text/plain;base64,aGVsbG8="), None);
        assert_eq!(classify("data:image/svg+xml,<svg/>"), None);
        assert_eq!(classify("data:image/png;base64,!!!"), None);
        assert_eq!(classify("ftp://ex.com/a.png"), None);
        assert_eq!(classify("javascript:alert(1)"), None);
        assert_eq!(classify("just words"), None);
    }
}
