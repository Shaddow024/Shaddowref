//! The `.shref` board file: a zip with `board.json` and `images/<blake3>.<ext>`.
//!
//! `board.json` is deflate-compressed and written first. Image originals are stored
//! uncompressed (they are already compressed) and deduplicated by content hash.

use crate::board::{AssetId, Board, Item};
use crate::geometry::Vec2;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Version 4: frames may be members of frames (nesting); same shape as version 3, but older
/// apps would reject a frame with a `"frame"` field as invalid, so only boards that actually
/// nest frames are written as version 4 (older apps then say "saved by a newer Shaddowref"),
/// everything else stays version 3. Version 3: elements have explicit frame memberships
/// (`"frame"`). Version 2: items are tagged elements (`"type"`). Version 1: images only,
/// untagged. Older files are migrated on read.
pub const FORMAT_VERSION: u32 = 4;
/// The version written for boards without nested frames.
const FLAT_FORMAT_VERSION: u32 = 3;

/// The format version `items` need: 4 if a frame belongs to a frame, else 3.
fn version_for(items: &[Item]) -> u32 {
    let frames: HashSet<_> = items
        .iter()
        .filter(|i| i.as_frame().is_some())
        .map(|i| i.id)
        .collect();
    let nested = items
        .iter()
        .any(|i| i.as_frame().is_some() && i.frame.is_some_and(|f| frames.contains(&f)));
    if nested {
        FORMAT_VERSION
    } else {
        FLAT_FORMAT_VERSION
    }
}

/// Value of the `format` marker in `board.json`.
const FORMAT_MARKER: &str = "shaddowref";
const BOARD_JSON: &str = "board.json";
/// Refuse to inflate a `board.json` larger than this (zip bomb guard).
const MAX_BOARD_JSON: u64 = 256 * 1024 * 1024;
/// Refuse to read an image entry larger than this (zip bomb guard).
pub const MAX_IMAGE_BYTES: u64 = 512 * 1024 * 1024;

pub type AssetBytes = Arc<[u8]>;

/// Saved camera position.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub pan: Vec2,
    pub zoom: f64,
}

/// Everything in a board file except the image bytes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Document {
    pub items: Vec<Item>,
    pub view: Option<View>,
}

#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not a valid .shref archive: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("invalid board.json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("not a Shaddowref board")]
    NotABoard,
    #[error("board was saved by a newer Shaddowref (format version {0})")]
    UnsupportedVersion(u32),
    #[error("image {0} is missing from the board file")]
    MissingAsset(AssetId),
    #[error("image {0} is corrupt (hash mismatch)")]
    CorruptAsset(AssetId),
    #[error("invalid board: {0}")]
    InvalidBoard(#[from] crate::board::BoardError),
    #[error("{0} is too large")]
    TooLarge(String),
}

#[derive(Debug, Serialize, Deserialize)]
struct AssetEntry {
    id: AssetId,
    file: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    view: Option<View>,
    items: Vec<Item>,
    assets: Vec<AssetEntry>,
}

/// File extension for image bytes by magic number: "png", "jpg", "webp", "gif", "bmp", "tiff", else "bin".
pub fn sniff_extension(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "jpg"
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        "webp"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "gif"
    } else if bytes.starts_with(b"BM") {
        "bmp"
    } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        "tiff"
    } else {
        "bin"
    }
}

/// Distinct assets referenced by `items`, in first-use order.
fn referenced_assets(items: &[Item]) -> Vec<&AssetId> {
    let mut seen = HashSet::new();
    items
        .iter()
        .filter_map(Item::asset)
        .filter(|id| seen.insert(*id))
        .collect()
}

/// Bring an older `board.json` to the current shape.
fn migrate(mut value: serde_json::Value, version: u64) -> serde_json::Value {
    if version < 2
        && let Some(items) = value.get_mut("items").and_then(|i| i.as_array_mut())
    {
        // v1 items were all images and carried no type tag.
        for item in items {
            if let Some(obj) = item.as_object_mut() {
                obj.entry("type").or_insert_with(|| "image".into());
            }
        }
    }
    value
}

/// A manifest path must be a plain relative path inside the archive.
fn is_safe_entry_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', ':', '\0'])
        && path
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != "..")
}

/// Write a .shref archive. Only assets referenced by `doc.items` are written (each once).
/// Errors with `MissingAsset` if an item references an asset not in `assets`.
pub fn write_shref<W: Write + Seek>(
    w: W,
    doc: &Document,
    assets: &HashMap<AssetId, AssetBytes>,
) -> Result<(), FormatError> {
    // Resolve everything before writing a single byte.
    let mut files = Vec::new();
    for id in referenced_assets(&doc.items) {
        let bytes = assets
            .get(id)
            .ok_or_else(|| FormatError::MissingAsset(id.clone()))?;
        let name = format!("images/{id}.{}", sniff_extension(bytes));
        files.push((id, name, bytes));
    }
    let manifest = Manifest {
        format: FORMAT_MARKER.to_owned(),
        version: version_for(&doc.items),
        view: doc.view,
        items: doc.items.clone(),
        assets: files
            .iter()
            .map(|(id, name, _)| AssetEntry {
                id: (*id).clone(),
                file: name.clone(),
            })
            .collect(),
    };
    let json = serde_json::to_vec_pretty(&manifest)?;

    let mut zip = ZipWriter::new(w);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file(BOARD_JSON, deflated)?;
    zip.write_all(&json)?;
    for (_, name, bytes) in &files {
        let stored = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .large_file(bytes.len() as u64 >= u64::from(u32::MAX));
        zip.start_file(name.as_str(), stored)?;
        zip.write_all(bytes)?;
    }
    zip.finish()?.flush()?;
    Ok(())
}

/// Read a .shref archive, validating it. Returns only the referenced assets.
pub fn read_shref<R: Read + Seek>(
    r: R,
) -> Result<(Document, HashMap<AssetId, AssetBytes>), FormatError> {
    read_shref_with_limit(r, MAX_IMAGE_BYTES)
}

/// [`read_shref`] with an injectable per-image size cap.
fn read_shref_with_limit<R: Read + Seek>(
    r: R,
    max_image_bytes: u64,
) -> Result<(Document, HashMap<AssetId, AssetBytes>), FormatError> {
    let mut zip = ZipArchive::new(r)?;

    let mut json = Vec::new();
    match zip.by_name(BOARD_JSON) {
        Ok(f) => f.take(MAX_BOARD_JSON).read_to_end(&mut json)?,
        Err(zip::result::ZipError::FileNotFound) => return Err(FormatError::NotABoard),
        Err(e) => return Err(e.into()),
    };
    // Check marker and version before the full parse: a newer format may have a different shape.
    let value: serde_json::Value = serde_json::from_slice(&json)?;
    if value.get("format").and_then(|f| f.as_str()) != Some(FORMAT_MARKER) {
        return Err(FormatError::NotABoard);
    }
    let version = value
        .get("version")
        .and_then(|v| v.as_u64())
        .ok_or(FormatError::NotABoard)?;
    if version > u64::from(FORMAT_VERSION) {
        return Err(FormatError::UnsupportedVersion(
            u32::try_from(version).unwrap_or(u32::MAX),
        ));
    }
    let manifest: Manifest = serde_json::from_value(migrate(value, version))?;
    if manifest.assets.iter().any(|a| !is_safe_entry_path(&a.file)) {
        return Err(FormatError::NotABoard);
    }

    let mut items = manifest.items;
    // Boards from before frame memberships (< v3): derive them from what's inside each frame.
    if version < 3 {
        crate::frames::assign_by_containment(&mut items);
    }
    // Hand-edited files might put a frame inside itself.
    crate::frames::break_cycles(&mut items);
    let board = Board::from_items(items)?;
    let items = board.items();
    let mut assets = HashMap::new();
    for id in referenced_assets(items) {
        let entry = manifest
            .assets
            .iter()
            .find(|a| &a.id == id)
            .ok_or_else(|| FormatError::MissingAsset(id.clone()))?;
        let mut bytes = Vec::new();
        match zip.by_name(&entry.file) {
            Ok(f) => {
                if f.size() > max_image_bytes {
                    return Err(FormatError::TooLarge(entry.file.clone()));
                }
                // The declared size may lie: never read more than the cap (+1 to detect overflow).
                f.take(max_image_bytes.saturating_add(1))
                    .read_to_end(&mut bytes)?;
                if bytes.len() as u64 > max_image_bytes {
                    return Err(FormatError::TooLarge(entry.file.clone()));
                }
            }
            Err(zip::result::ZipError::FileNotFound) => {
                return Err(FormatError::MissingAsset(id.clone()));
            }
            Err(e) => return Err(e.into()),
        };
        if &AssetId::from_bytes(&bytes) != id {
            return Err(FormatError::CorruptAsset(id.clone()));
        }
        assets.insert(id.clone(), AssetBytes::from(bytes));
    }

    let doc = Document {
        items: items.to_vec(),
        view: manifest.view,
    };
    Ok((doc, assets))
}

/// Atomically save to `path`: write a temp file in the same directory, fsync it, rename over `path`.
/// Creates the parent directory if missing. On error, an existing file at `path` is untouched
/// and the temp file is removed.
pub fn save_atomic(
    path: &Path,
    doc: &Document,
    assets: &HashMap<AssetId, AssetBytes>,
) -> Result<(), FormatError> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    if path.file_name().is_none() {
        return Err(
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a file path").into(),
        );
    }
    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&dir)?;

    // Short name independent of the target's, so long target names can't exceed NAME_MAX.
    // Same directory as the target so the rename stays atomic.
    let tmp = dir.join(format!(
        ".shaddowref-{}-{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));

    let result = (|| -> Result<(), FormatError> {
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        // Keep the permissions of the file being replaced.
        if let Ok(meta) = fs::metadata(path) {
            let _ = file.set_permissions(meta.permissions());
        }
        let mut w = BufWriter::new(file);
        write_shref(&mut w, doc, assets)?;
        let file = w.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    })();

    match result {
        Ok(()) => {
            // Persist the rename itself; best effort (not supported everywhere).
            if let Ok(d) = File::open(&dir) {
                let _ = d.sync_all();
            }
            Ok(())
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Open and [`read_shref`] a file.
pub fn load(path: &Path) -> Result<(Document, HashMap<AssetId, AssetBytes>), FormatError> {
    read_shref(BufReader::new(File::open(path)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{BoardError, ItemId};
    #[allow(unused_imports)]
    use crate::board::{ImageData, ItemKind, TestImage};
    use std::io::Cursor;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake png data";
    const JPG: &[u8] = b"\xff\xd8\xff\xe0fake jpeg data";
    const GIF: &[u8] = b"GIF89afake gif data";

    fn asset(bytes: &[u8]) -> (AssetId, AssetBytes) {
        (AssetId::from_bytes(bytes), Arc::from(bytes))
    }

    fn item(id: u64, bytes: &[u8], pos: (f64, f64), scale: f64) -> Item {
        Item {
            id: ItemId(id),
            position: Vec2::new(pos.0, pos.1),
            frame: None,
            kind: ItemKind::Image(ImageData {
                asset: AssetId::from_bytes(bytes),
                size: Vec2::new(640.0, 480.0),
                scale,
                look: Default::default(),
                name: None,
                added: None,
            }),
        }
    }

    fn assets_of(list: &[&[u8]]) -> HashMap<AssetId, AssetBytes> {
        list.iter().map(|b| asset(b)).collect()
    }

    fn sample() -> (Document, HashMap<AssetId, AssetBytes>) {
        let doc = Document {
            items: vec![
                item(5, JPG, (0.1, -0.7), 0.333),
                item(2, PNG, (-1234.5625, 98.125), 2.0),
                item(9, GIF, (1e-7, 3.0e6), 1.0),
            ],
            view: Some(View {
                pan: Vec2::new(-12.75, 0.3),
                zoom: 1.7,
            }),
        };
        (doc, assets_of(&[PNG, JPG, GIF]))
    }

    fn write_vec(doc: &Document, assets: &HashMap<AssetId, AssetBytes>) -> Vec<u8> {
        let mut c = Cursor::new(Vec::new());
        write_shref(&mut c, doc, assets).unwrap();
        c.into_inner()
    }

    fn read_vec(bytes: Vec<u8>) -> Result<(Document, HashMap<AssetId, AssetBytes>), FormatError> {
        read_shref(Cursor::new(bytes))
    }

    fn entry_names(bytes: &[u8]) -> Vec<String> {
        let z = ZipArchive::new(Cursor::new(bytes)).unwrap();
        z.file_names().map(|n| n.unwrap().into_owned()).collect()
    }

    /// Build an archive by hand from (name, bytes) pairs.
    fn raw_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            z.start_file(*name, SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn manifest_json(version: u32, items: &[Item], assets: &[(&AssetId, &str)]) -> Vec<u8> {
        let assets: Vec<_> = assets
            .iter()
            .map(|(id, file)| serde_json::json!({"id": id, "file": file}))
            .collect();
        serde_json::to_vec(&serde_json::json!({
            "format": "shaddowref",
            "version": version,
            "view": null,
            "items": items,
            "assets": assets,
        }))
        .unwrap()
    }

    fn temp_dir(name: &str) -> PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "shaddowref-test-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    // ---- sniffing ----

    #[test]
    fn current_boards_keep_frames_without_members() {
        let frame = Item::frame(
            crate::board::ItemId(0),
            crate::geometry::Rect::from_origin_size(Vec2::ZERO, Vec2::new(1000.0, 1000.0)),
            "F",
        );
        let img = item(1, PNG, (10.0, 10.0), 1.0); // inside, deliberately not a member
        let doc = Document {
            items: vec![frame, img],
            view: None,
        };
        let assets = HashMap::from([(AssetId::from_bytes(PNG), AssetBytes::from(PNG))]);
        let mut cur = std::io::Cursor::new(Vec::new());
        write_shref(&mut cur, &doc, &assets).unwrap();
        cur.set_position(0);
        let (back, _) = read_shref(cur).unwrap();
        assert_eq!(
            back.items[1].frame, None,
            "no containment migration for current files"
        );
    }

    #[test]
    fn frame_memberships_are_derived_for_older_boards() {
        let frame = Item::frame(
            crate::board::ItemId(0),
            crate::geometry::Rect::from_origin_size(Vec2::ZERO, Vec2::new(1000.0, 1000.0)),
            "F",
        );
        let img = item(1, PNG, (10.0, 10.0), 1.0);
        let id = AssetId::from_bytes(PNG);
        let file = format!("images/{id}.png");
        let json = manifest_json(2, &[frame, img], &[(&id, &file)]);
        let (back, _) = read_vec(raw_zip(&[(BOARD_JSON, &json), (&file, PNG)])).unwrap();
        assert_eq!(back.items[1].frame, Some(crate::board::ItemId(0)));
    }

    fn nested_frames() -> Vec<Item> {
        let r = |x: f64, w: f64| {
            crate::geometry::Rect::from_origin_size(Vec2::new(x, x), Vec2::new(w, w))
        };
        let outer = Item::frame(crate::board::ItemId(0), r(0.0, 1000.0), "outer");
        let mut inner = Item::frame(crate::board::ItemId(1), r(100.0, 500.0), "inner");
        inner.frame = Some(crate::board::ItemId(0));
        vec![outer, inner]
    }

    #[test]
    fn nested_frames_round_trip_as_version_4_and_flat_boards_stay_version_3() {
        let save = |items: Vec<Item>| {
            let doc = Document { items, view: None };
            let mut cur = std::io::Cursor::new(Vec::new());
            write_shref(&mut cur, &doc, &HashMap::new()).unwrap();
            let bytes = cur.into_inner();
            let mut z = ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
            let mut json = String::new();
            z.by_name(BOARD_JSON)
                .unwrap()
                .read_to_string(&mut json)
                .unwrap();
            let v: serde_json::Value = serde_json::from_str(&json).unwrap();
            (v["version"].as_u64().unwrap(), bytes)
        };
        let (version, bytes) = save(nested_frames());
        assert_eq!(version, 4);
        let (back, _) = read_vec(bytes).unwrap();
        assert_eq!(back.items, nested_frames());
        let mut flat = nested_frames();
        flat[1].frame = None;
        assert_eq!(
            save(flat).0,
            3,
            "older apps can still open boards without nesting"
        );
    }

    #[test]
    fn membership_cycles_in_a_file_are_broken_on_read() {
        let mut items = nested_frames();
        items[0].frame = Some(crate::board::ItemId(1));
        let json = manifest_json(FORMAT_VERSION, &items, &[]);
        let (back, _) = read_vec(raw_zip(&[(BOARD_JSON, &json)])).unwrap();
        let cyclic = back.items.iter().filter(|i| i.frame.is_some()).count();
        assert_eq!(cyclic, 1, "one link of the loop is dropped");
    }

    #[test]
    fn older_boards_nest_frames_by_containment() {
        let mut items = nested_frames();
        items[1].frame = None;
        let json = manifest_json(2, &items, &[]);
        let (back, _) = read_vec(raw_zip(&[(BOARD_JSON, &json)])).unwrap();
        assert_eq!(back.items[1].frame, Some(crate::board::ItemId(0)));
    }

    #[test]
    fn version_1_boards_are_migrated() {
        let json = br#"{"format":"shaddowref","version":1,"view":null,
            "items":[{"id":0,"asset":"ASSET","position":{"x":1.0,"y":2.0},"size":{"x":3.0,"y":4.0},"scale":1.5}],
            "assets":[{"id":"ASSET","file":"images/a.png"}]}"#;
        let bytes = PNG;
        let id = AssetId::from_bytes(bytes);
        let json = String::from_utf8_lossy(json).replace("ASSET", id.as_str());
        let mut cur = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut cur);
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("board.json", opts).unwrap();
            std::io::Write::write_all(&mut zip, json.as_bytes()).unwrap();
            zip.start_file("images/a.png", opts).unwrap();
            std::io::Write::write_all(&mut zip, bytes).unwrap();
            zip.finish().unwrap();
        }
        cur.set_position(0);
        let (doc, assets) = read_shref(cur).unwrap();
        assert_eq!(doc.items.len(), 1);
        let img = doc.items[0].as_image().expect("v1 items become images");
        assert_eq!((img.scale, img.asset.clone()), (1.5, id.clone()));
        assert!(assets.contains_key(&id));
    }

    #[test]
    fn notes_round_trip_without_assets() {
        let note = Item::note(
            crate::board::ItemId(7),
            Vec2::new(5.0, 6.0),
            "hello **world**",
            Vec2::new(200.0, 80.0),
        );
        let doc = Document {
            items: vec![note.clone()],
            view: None,
        };
        let mut cur = std::io::Cursor::new(Vec::new());
        write_shref(&mut cur, &doc, &HashMap::new()).unwrap();
        cur.set_position(0);
        let (back, assets) = read_shref(cur).unwrap();
        assert_eq!(back.items, vec![note]);
        assert!(assets.is_empty());
    }

    #[test]
    fn sniff_extension_by_magic() {
        assert_eq!(sniff_extension(PNG), "png");
        assert_eq!(sniff_extension(JPG), "jpg");
        assert_eq!(sniff_extension(b"RIFF\x10\0\0\0WEBPVP8 "), "webp");
        assert_eq!(sniff_extension(b"GIF87a..."), "gif");
        assert_eq!(sniff_extension(GIF), "gif");
        assert_eq!(sniff_extension(b"BM\0\0\0\0"), "bmp");
        assert_eq!(sniff_extension(b"II*\0rest"), "tiff");
        assert_eq!(sniff_extension(b"MM\0*rest"), "tiff");
    }

    #[test]
    fn sniff_extension_unknown() {
        assert_eq!(sniff_extension(b""), "bin");
        assert_eq!(sniff_extension(b"hello world"), "bin");
        assert_eq!(sniff_extension(b"RIFF\x10\0\0\0WAVEfmt "), "bin");
        assert_eq!(sniff_extension(b"\x89PN"), "bin");
    }

    // ---- round trips ----

    #[test]
    fn round_trip_preserves_everything() {
        let (doc, assets) = sample();
        let (back, back_assets) = read_vec(write_vec(&doc, &assets)).unwrap();
        assert_eq!(back, doc);
        assert_eq!(back_assets, assets);
    }

    #[test]
    fn round_trip_without_view() {
        let (mut doc, assets) = sample();
        doc.view = None;
        let (back, _) = read_vec(write_vec(&doc, &assets)).unwrap();
        assert_eq!(back, doc);
    }

    #[test]
    fn empty_board_round_trip() {
        let doc = Document::default();
        let bytes = write_vec(&doc, &HashMap::new());
        assert_eq!(entry_names(&bytes), vec![BOARD_JSON]);
        let (back, assets) = read_vec(bytes).unwrap();
        assert_eq!(back, doc);
        assert!(assets.is_empty());
    }

    #[test]
    fn layout_board_json_first_images_stored() {
        let (doc, assets) = sample();
        let bytes = write_vec(&doc, &assets);
        let names = entry_names(&bytes);
        assert_eq!(names[0], BOARD_JSON);
        let mut z = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        assert_eq!(
            z.by_name(BOARD_JSON).unwrap().compression(),
            CompressionMethod::Deflated
        );
        let png = format!("images/{}.png", AssetId::from_bytes(PNG));
        let jpg = format!("images/{}.jpg", AssetId::from_bytes(JPG));
        for name in [&png, &jpg] {
            let mut f = z.by_name(name).unwrap();
            assert_eq!(f.compression(), CompressionMethod::Stored);
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            assert!(data == PNG || data == JPG);
        }
        let mut json = String::new();
        z.by_name(BOARD_JSON)
            .unwrap()
            .read_to_string(&mut json)
            .unwrap();
        assert!(json.contains('\n'), "board.json should be pretty-printed");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["format"], "shaddowref");
        assert_eq!(v["version"], FLAT_FORMAT_VERSION);
        assert_eq!(v["view"]["zoom"], 1.7);
        assert_eq!(v["assets"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn shared_asset_is_stored_once() {
        let doc = Document {
            items: vec![
                item(0, PNG, (0.0, 0.0), 1.0),
                item(1, PNG, (10.0, 0.0), 0.5),
            ],
            view: None,
        };
        let assets = assets_of(&[PNG]);
        let bytes = write_vec(&doc, &assets);
        assert_eq!(entry_names(&bytes).len(), 2, "board.json + one image");
        let (back, back_assets) = read_vec(bytes).unwrap();
        assert_eq!(back, doc);
        assert_eq!(back_assets.len(), 1);
    }

    #[test]
    fn unreferenced_assets_are_not_written() {
        let doc = Document {
            items: vec![item(0, PNG, (0.0, 0.0), 1.0)],
            view: None,
        };
        let assets = assets_of(&[PNG, JPG, GIF]);
        let bytes = write_vec(&doc, &assets);
        let names = entry_names(&bytes);
        assert_eq!(names.len(), 2);
        assert!(names[1].ends_with(".png"));
        let (_, back_assets) = read_vec(bytes).unwrap();
        assert_eq!(back_assets, assets_of(&[PNG]));
    }

    // ---- errors ----

    #[test]
    fn write_missing_asset_errors() {
        let (doc, mut assets) = sample();
        assets.remove(&AssetId::from_bytes(GIF));
        let mut c = Cursor::new(Vec::new());
        match write_shref(&mut c, &doc, &assets) {
            Err(FormatError::MissingAsset(id)) => assert_eq!(id, AssetId::from_bytes(GIF)),
            other => panic!("expected MissingAsset, got {other:?}"),
        }
    }

    #[test]
    fn read_missing_asset_file_errors() {
        let it = item(0, PNG, (0.0, 0.0), 1.0);
        let id = it.im().asset.clone();
        let file = format!("images/{id}.png");
        let json = manifest_json(1, &[it], &[(&id, &file)]);
        match read_vec(raw_zip(&[(BOARD_JSON, &json)])) {
            Err(FormatError::MissingAsset(got)) => assert_eq!(got, id),
            other => panic!("expected MissingAsset, got {other:?}"),
        }
    }

    #[test]
    fn read_missing_manifest_entry_errors() {
        let it = item(0, PNG, (0.0, 0.0), 1.0);
        let id = it.im().asset.clone();
        let json = manifest_json(1, &[it], &[]);
        let file = format!("images/{id}.png");
        match read_vec(raw_zip(&[(BOARD_JSON, &json), (&file, PNG)])) {
            Err(FormatError::MissingAsset(got)) => assert_eq!(got, id),
            other => panic!("expected MissingAsset, got {other:?}"),
        }
    }

    #[test]
    fn read_uses_manifest_file_path() {
        let it = item(0, PNG, (0.0, 0.0), 1.0);
        let id = it.im().asset.clone();
        let json = manifest_json(
            1,
            std::slice::from_ref(&it),
            &[(&id, "images/whatever.dat")],
        );
        let (doc, assets) = read_vec(raw_zip(&[
            (BOARD_JSON, &json),
            ("images/whatever.dat", PNG),
        ]))
        .unwrap();
        assert_eq!(doc.items, vec![it]);
        assert_eq!(&*assets[&id], PNG);
    }

    #[test]
    fn corrupt_asset_is_detected() {
        let it = item(0, PNG, (0.0, 0.0), 1.0);
        let id = it.im().asset.clone();
        let file = format!("images/{id}.png");
        let json = manifest_json(1, &[it], &[(&id, &file)]);
        let mut tampered = PNG.to_vec();
        *tampered.last_mut().unwrap() ^= 0xff;
        match read_vec(raw_zip(&[(BOARD_JSON, &json), (&file, &tampered)])) {
            Err(FormatError::CorruptAsset(got)) => assert_eq!(got, id),
            other => panic!("expected CorruptAsset, got {other:?}"),
        }
    }

    #[test]
    fn newer_version_is_unsupported() {
        let json = manifest_json(FORMAT_VERSION + 1, &[], &[]);
        assert!(matches!(
            read_vec(raw_zip(&[(BOARD_JSON, &json)])),
            Err(FormatError::UnsupportedVersion(v)) if v == FORMAT_VERSION + 1
        ));
        // A newer version may change the shape entirely; still report the version.
        let json = br#"{"format": "shaddowref", "version": 7, "items": "something else"}"#;
        assert!(matches!(
            read_vec(raw_zip(&[(BOARD_JSON, json)])),
            Err(FormatError::UnsupportedVersion(7))
        ));
    }

    #[test]
    fn missing_board_json_is_not_a_board() {
        assert!(matches!(
            read_vec(raw_zip(&[("images/x.png", PNG)])),
            Err(FormatError::NotABoard)
        ));
    }

    #[test]
    fn wrong_or_missing_marker_is_not_a_board() {
        for json in [
            &br#"{"format": "pureref", "version": 1, "view": null, "items": [], "assets": []}"#[..],
            br#"{"version": 1, "view": null, "items": [], "assets": []}"#,
            br#"[1, 2, 3]"#,
        ] {
            assert!(matches!(
                read_vec(raw_zip(&[(BOARD_JSON, json)])),
                Err(FormatError::NotABoard)
            ));
        }
    }

    #[test]
    fn malformed_json_is_json_error() {
        assert!(matches!(
            read_vec(raw_zip(&[(BOARD_JSON, b"{not json")])),
            Err(FormatError::Json(_))
        ));
        let bad_items =
            br#"{"format": "shaddowref", "version": 1, "view": null, "items": 3, "assets": []}"#;
        assert!(matches!(
            read_vec(raw_zip(&[(BOARD_JSON, bad_items)])),
            Err(FormatError::Json(_))
        ));
    }

    #[test]
    fn not_a_zip_is_zip_error() {
        assert!(matches!(
            read_vec(b"definitely not a zip file".to_vec()),
            Err(FormatError::Zip(_))
        ));
    }

    #[test]
    fn path_traversal_in_manifest_is_rejected() {
        let it = item(0, PNG, (0.0, 0.0), 1.0);
        let id = it.im().asset.clone();
        for bad in [
            "../evil.png",
            "images/../../evil.png",
            "/etc/passwd",
            "images\\..\\evil.png",
            "C:/evil.png",
            "",
        ] {
            let json = manifest_json(1, std::slice::from_ref(&it), &[(&id, bad)]);
            assert!(
                matches!(
                    read_vec(raw_zip(&[(BOARD_JSON, &json), ("images/x.png", PNG)])),
                    Err(FormatError::NotABoard)
                ),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn duplicate_item_ids_are_rejected() {
        let a = item(3, PNG, (0.0, 0.0), 1.0);
        let b = item(3, PNG, (5.0, 0.0), 1.0);
        let id = a.im().asset.clone();
        let file = format!("images/{id}.png");
        let json = manifest_json(1, &[a, b], &[(&id, &file)]);
        assert!(matches!(
            read_vec(raw_zip(&[(BOARD_JSON, &json), (&file, PNG)])),
            Err(FormatError::InvalidBoard(BoardError::DuplicateId(ItemId(
                3
            ))))
        ));
    }

    /// Archive with one item whose image entry holds `data` (stored, or deflated if `deflate`).
    fn single_image_zip(data: &[u8], deflate: bool) -> (Vec<u8>, String) {
        let mut it = item(0, PNG, (0.0, 0.0), 1.0);
        it.imm().asset = AssetId::from_bytes(data);
        let id = it.im().asset.clone();
        let file = format!("images/{id}.png");
        let json = manifest_json(1, &[it], &[(&id, &file)]);
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        z.start_file(BOARD_JSON, SimpleFileOptions::default())
            .unwrap();
        z.write_all(&json).unwrap();
        let method = if deflate {
            CompressionMethod::Deflated
        } else {
            CompressionMethod::Stored
        };
        z.start_file(
            file.as_str(),
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        z.write_all(data).unwrap();
        (z.finish().unwrap().into_inner(), file)
    }

    #[test]
    fn oversized_image_entry_is_rejected() {
        let data = vec![0u8; 101];
        for deflate in [false, true] {
            let (bytes, file) = single_image_zip(&data, deflate);
            match read_shref_with_limit(Cursor::new(bytes), 100) {
                Err(FormatError::TooLarge(name)) => assert_eq!(name, file),
                other => panic!("expected TooLarge, got {other:?}"),
            }
        }
    }

    #[test]
    fn image_entry_at_limit_is_accepted() {
        let data = vec![7u8; 100];
        for deflate in [false, true] {
            let (bytes, _) = single_image_zip(&data, deflate);
            let (_, assets) = read_shref_with_limit(Cursor::new(bytes), 100).unwrap();
            assert_eq!(&*assets[&AssetId::from_bytes(&data)], &data[..]);
        }
    }

    #[test]
    fn image_size_cap_is_512_mib() {
        assert_eq!(MAX_IMAGE_BYTES, 512 * 1024 * 1024);
    }

    #[test]
    fn invalid_geometry_in_board_json_is_rejected() {
        let id = AssetId::from_bytes(PNG);
        let file = format!("images/{id}.png");
        let base = item(4, PNG, (0.0, 0.0), 1.0);
        let mut cases = Vec::new();
        for scale in [0.0, -1.0] {
            let mut it = base.clone();
            it.imm().scale = scale;
            cases.push(it);
        }
        for size in [Vec2::new(0.0, 10.0), Vec2::new(10.0, -3.0)] {
            let mut it = base.clone();
            it.imm().size = size;
            cases.push(it);
        }
        for it in cases {
            let json = manifest_json(1, std::slice::from_ref(&it), &[(&id, &file)]);
            assert!(
                matches!(
                    read_vec(raw_zip(&[(BOARD_JSON, &json), (&file, PNG)])),
                    Err(FormatError::InvalidBoard(BoardError::InvalidGeometry(
                        ItemId(4)
                    )))
                ),
                "{it:?} should be rejected"
            );
        }
        // Huge but finite values are valid geometry.
        let mut it = base.clone();
        it.position = Vec2::new(-1e300, 1e300);
        it.imm().scale = 1e300;
        let json = manifest_json(1, std::slice::from_ref(&it), &[(&id, &file)]);
        let (doc, _) = read_vec(raw_zip(&[(BOARD_JSON, &json), (&file, PNG)])).unwrap();
        assert_eq!(doc.items, vec![it]);
    }

    #[test]
    fn read_returns_only_referenced_assets() {
        let it = item(0, PNG, (0.0, 0.0), 1.0);
        let (pid, jid) = (AssetId::from_bytes(PNG), AssetId::from_bytes(JPG));
        let json = manifest_json(1, &[it], &[(&pid, "images/a.png"), (&jid, "images/b.jpg")]);
        let (_, assets) = read_vec(raw_zip(&[
            (BOARD_JSON, &json),
            ("images/a.png", PNG),
            ("images/b.jpg", JPG),
        ]))
        .unwrap();
        assert_eq!(assets, assets_of(&[PNG]));
    }

    // ---- files ----

    fn dir_entries(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn save_atomic_writes_loadable_file_without_leftovers() {
        let dir = temp_dir("save");
        let path = dir.join("board.shref");
        let (doc, assets) = sample();
        save_atomic(&path, &doc, &assets).unwrap();
        let (back, back_assets) = load(&path).unwrap();
        assert_eq!((back, back_assets), (doc, assets));
        assert_eq!(dir_entries(&dir), vec!["board.shref"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_atomic_replaces_existing_file() {
        let dir = temp_dir("replace");
        let path = dir.join("board.shref");
        fs::write(&path, b"old contents").unwrap();
        let (doc, assets) = sample();
        save_atomic(&path, &doc, &assets).unwrap();
        assert_eq!(load(&path).unwrap().0, doc);
        let empty = Document::default();
        save_atomic(&path, &empty, &HashMap::new()).unwrap();
        assert_eq!(load(&path).unwrap().0, empty);
        assert_eq!(dir_entries(&dir), vec!["board.shref"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_atomic_creates_parent_dirs() {
        let dir = temp_dir("parents");
        let path = dir.join("a").join("b").join("board.shref");
        let (doc, assets) = sample();
        save_atomic(&path, &doc, &assets).unwrap();
        assert_eq!(load(&path).unwrap().0, doc);
        assert_eq!(dir_entries(path.parent().unwrap()), vec!["board.shref"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_atomic_failure_keeps_existing_file_and_cleans_up() {
        let dir = temp_dir("fail");
        let path = dir.join("board.shref");
        fs::write(&path, b"old contents").unwrap();
        let (doc, mut assets) = sample();
        assets.remove(&AssetId::from_bytes(PNG));
        assert!(matches!(
            save_atomic(&path, &doc, &assets),
            Err(FormatError::MissingAsset(_))
        ));
        assert_eq!(fs::read(&path).unwrap(), b"old contents");
        assert_eq!(dir_entries(&dir), vec!["board.shref"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_atomic_handles_long_file_names() {
        let dir = temp_dir("longname");
        let name = format!("{}.shref", "x".repeat(250 - ".shref".len()));
        assert_eq!(name.len(), 250);
        let path = dir.join(&name);
        // Skip if the test filesystem cannot hold the final name itself.
        if fs::write(&path, b"probe").is_err() {
            eprintln!("skipping: filesystem rejects a {}-byte name", name.len());
            fs::remove_dir_all(&dir).unwrap();
            return;
        }
        fs::remove_file(&path).unwrap();
        let (doc, assets) = sample();
        save_atomic(&path, &doc, &assets).unwrap();
        assert_eq!(load(&path).unwrap().0, doc);
        assert_eq!(dir_entries(&dir), vec![name]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_missing_path_is_io_error() {
        let dir = temp_dir("missing");
        assert!(matches!(
            load(&dir.join("nope.shref")),
            Err(FormatError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound
        ));
        fs::remove_dir_all(&dir).unwrap();
    }
}
