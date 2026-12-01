//! Tool arguments (JSON-schema'd for MCP clients) and their pure mapping to IPC requests.
//!
//! Every `to_request` validates what the protocol can't express (exactly one image source,
//! a full frame rectangle, …) so the model gets a clear error before anything is sent.

use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;
use shaddowref_core::board::{Item, ItemId};
use shaddowref_core::geometry::{Rect, Vec2};
use shaddowref_ipc::{ImageSource, Request};
use std::path::PathBuf;

/// A validation error, shown to the model as the tool's error text.
pub type ArgError = String;

fn ids(raw: &[u64]) -> Vec<ItemId> {
    raw.iter().copied().map(ItemId).collect()
}

fn non_empty_ids(raw: &[u64]) -> Result<Vec<ItemId>, ArgError> {
    if raw.is_empty() {
        return Err("`ids` must contain at least one element id".into());
    }
    Ok(ids(raw))
}

fn finite(name: &str, v: f64) -> Result<f64, ArgError> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("`{name}` must be a finite number"))
    }
}

/// Both or neither of `x`/`y`.
fn optional_point(x: Option<f64>, y: Option<f64>) -> Result<Option<Vec2>, ArgError> {
    match (x, y) {
        (None, None) => Ok(None),
        (Some(x), Some(y)) => Ok(Some(Vec2::new(finite("x", x)?, finite("y", y)?))),
        _ => Err("give both `x` and `y`, or neither".into()),
    }
}

fn positive(name: &str, v: Option<f64>) -> Result<Option<f64>, ArgError> {
    match v {
        Some(v) if !(v.is_finite() && v > 0.0) => Err(format!("`{name}` must be > 0")),
        v => Ok(v),
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct IdsArgs {
    /// Element ids.
    pub ids: Vec<u64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct OptionalIdsArgs {
    /// Element ids. Omit or leave empty for all elements.
    #[serde(default)]
    pub ids: Vec<u64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct AddImageArgs {
    /// Absolute path of a local image file (png, jpeg, webp, gif, bmp, tiff).
    pub path: Option<String>,
    /// http(s) URL to download the image from.
    pub url: Option<String>,
    /// Base64-encoded image file bytes.
    pub base64: Option<String>,
    /// World x of the image center (default: center of the current view).
    pub x: Option<f64>,
    /// World y of the image center.
    pub y: Option<f64>,
    /// File name to remember for the image (e.g. `forest.jpg`; one path component). Default:
    /// the file name of `path`/`url`.
    pub name: Option<String>,
}

impl AddImageArgs {
    pub fn to_request(&self) -> Result<Request, ArgError> {
        let given = |s: &Option<String>| s.as_deref().is_some_and(|s| !s.trim().is_empty());
        let sources = [&self.path, &self.url, &self.base64]
            .into_iter()
            .filter(|s| given(s))
            .count();
        if sources != 1 {
            return Err("give exactly one image source: `path`, `url` or `base64`".into());
        }
        let source = if let Some(p) = self.path.as_ref().filter(|_| given(&self.path)) {
            let p = PathBuf::from(p);
            if !p.is_absolute() {
                return Err("`path` must be absolute".into());
            }
            ImageSource::Path(p)
        } else if let Some(u) = self.url.as_ref().filter(|_| given(&self.url)) {
            if !(u.starts_with("http://") || u.starts_with("https://")) {
                return Err("`url` must start with http:// or https://".into());
            }
            ImageSource::Url(u.clone())
        } else {
            ImageSource::Base64(self.base64.clone().unwrap_or_default())
        };
        let name = match self.name.as_deref() {
            Some(n) if !shaddowref_core::image_name::is_valid(n) => {
                return Err(
                    "`name` must be a file name: not blank, no `/`, no control characters".into(),
                );
            }
            n => n.map(str::to_owned),
        };
        Ok(Request::AddImage {
            source,
            at: optional_point(self.x, self.y)?,
            name,
        })
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct AddNoteArgs {
    /// Note text (plain text, may contain newlines).
    pub text: String,
    /// World x of the note's top-left corner (default: near the current view).
    pub x: Option<f64>,
    /// World y of the note's top-left corner.
    pub y: Option<f64>,
    /// Font size in world units.
    pub font_size: Option<f64>,
    /// Text box width in world units; the height fits the text.
    pub width: Option<f64>,
}

impl AddNoteArgs {
    pub fn to_request(&self) -> Result<Request, ArgError> {
        if self.text.trim().is_empty() {
            return Err("`text` must not be empty".into());
        }
        Ok(Request::AddNote {
            text: self.text.clone(),
            at: optional_point(self.x, self.y)?,
            font_size: positive("font_size", self.font_size)?,
            width: positive("width", self.width)?,
        })
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct AddFrameArgs {
    /// Frame title shown above it.
    #[serde(default)]
    pub title: String,
    /// Put the frame around these elements (with a margin). Alternative to x/y/width/height.
    #[serde(default)]
    pub around: Vec<u64>,
    /// World x of the frame's top-left corner (needs y, width and height too).
    pub x: Option<f64>,
    /// World y of the frame's top-left corner.
    pub y: Option<f64>,
    /// Frame width in world units.
    pub width: Option<f64>,
    /// Frame height in world units.
    pub height: Option<f64>,
}

impl AddFrameArgs {
    pub fn to_request(&self) -> Result<Request, ArgError> {
        let rect_fields = [self.x, self.y, self.width, self.height];
        let rect_given = rect_fields.iter().filter(|v| v.is_some()).count();
        let rect = match (self.around.is_empty(), rect_given) {
            (false, 0) => None,
            (false, _) => return Err("give either `around` or x/y/width/height, not both".into()),
            (true, 4) => {
                let (x, y) = (
                    finite("x", self.x.unwrap_or(0.0))?,
                    finite("y", self.y.unwrap_or(0.0))?,
                );
                let w = positive("width", self.width)?.unwrap_or(0.0);
                let h = positive("height", self.height)?.unwrap_or(0.0);
                Some(Rect::from_origin_size(Vec2::new(x, y), Vec2::new(w, h)))
            }
            (true, _) => {
                return Err("give `around` (element ids) or all of x, y, width and height".into());
            }
        };
        Ok(Request::AddFrame {
            rect,
            around: ids(&self.around),
            title: self.title.clone(),
        })
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct AddArrowArgs {
    /// World x of the arrow's tail.
    pub from_x: f64,
    /// World y of the arrow's tail.
    pub from_y: f64,
    /// World x of the arrow's head.
    pub to_x: f64,
    /// World y of the arrow's head.
    pub to_y: f64,
}

impl AddArrowArgs {
    pub fn to_request(&self) -> Result<Request, ArgError> {
        let from = Vec2::new(
            finite("from_x", self.from_x)?,
            finite("from_y", self.from_y)?,
        );
        let to = Vec2::new(finite("to_x", self.to_x)?, finite("to_y", self.to_y)?);
        if from == to {
            return Err("the arrow needs a non-zero length (from != to)".into());
        }
        Ok(Request::AddArrow { from, to })
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct UpdateElementsArgs {
    /// Full element objects as returned by list_elements/get_elements, with changed fields.
    /// Matched by `id`; `type`, image asset and image size can't change.
    pub elements: Vec<serde_json::Value>,
}

impl UpdateElementsArgs {
    pub fn to_request(&self) -> Result<Request, ArgError> {
        if self.elements.is_empty() {
            return Err("`elements` must contain at least one element".into());
        }
        let items = self
            .elements
            .iter()
            .enumerate()
            .map(|(i, v)| {
                serde_json::from_value::<Item>(v.clone())
                    .map_err(|e| format!("elements[{i}] is not a valid element: {e}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Request::UpdateItems { items })
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct MoveElementsArgs {
    /// Element ids to move.
    pub ids: Vec<u64>,
    /// Horizontal offset in world units (positive = right).
    pub dx: f64,
    /// Vertical offset in world units (positive = down).
    pub dy: f64,
}

impl MoveElementsArgs {
    pub fn to_request(&self) -> Result<Request, ArgError> {
        Ok(Request::MoveItems {
            ids: non_empty_ids(&self.ids)?,
            delta: Vec2::new(finite("dx", self.dx)?, finite("dy", self.dy)?),
        })
    }
}

pub fn get_elements(a: &IdsArgs) -> Result<Request, ArgError> {
    Ok(Request::GetItems {
        ids: non_empty_ids(&a.ids)?,
    })
}

pub fn delete_elements(a: &IdsArgs) -> Result<Request, ArgError> {
    Ok(Request::DeleteItems {
        ids: non_empty_ids(&a.ids)?,
    })
}

/// Selecting nothing (empty ids) clears the selection, so empty is allowed here.
pub fn select(a: &OptionalIdsArgs) -> Request {
    Request::SetSelection { ids: ids(&a.ids) }
}

pub fn view(a: &OptionalIdsArgs) -> Request {
    Request::View { ids: ids(&a.ids) }
}

pub fn arrange(a: &OptionalIdsArgs) -> Request {
    Request::Arrange { ids: ids(&a.ids) }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SaveBoardArgs {
    /// Absolute path of the .shref file. Omit to save to the board's current file.
    pub path: Option<String>,
}

fn absolute(name: &str, p: &str) -> Result<PathBuf, ArgError> {
    let p = PathBuf::from(p);
    if p.is_absolute() {
        Ok(p)
    } else {
        Err(format!("`{name}` must be an absolute path"))
    }
}

impl SaveBoardArgs {
    pub fn to_request(&self) -> Result<Request, ArgError> {
        Ok(Request::Save {
            path: self
                .path
                .as_deref()
                .map(|p| absolute("path", p))
                .transpose()?,
        })
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct OpenBoardArgs {
    /// Absolute path of the .shref file to open.
    pub path: String,
    /// Open even if the current board has unsaved changes (they are lost).
    #[serde(default)]
    pub discard_unsaved: bool,
}

impl OpenBoardArgs {
    pub fn to_request(&self) -> Result<Request, ArgError> {
        Ok(Request::Open {
            path: absolute("path", &self.path)?,
            discard_unsaved: self.discard_unsaved,
        })
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ExportPngArgs {
    /// Absolute path of the PNG file to write.
    pub path: String,
    /// Elements to export. Omit for the whole board.
    #[serde(default)]
    pub ids: Vec<u64>,
}

impl ExportPngArgs {
    pub fn to_request(&self) -> Result<Request, ArgError> {
        Ok(Request::ExportPng {
            path: absolute("path", &self.path)?,
            ids: ids(&self.ids),
        })
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ScreenshotArgs {
    /// Elements to render. Omit for the whole board.
    #[serde(default)]
    pub ids: Vec<u64>,
    /// Maximum size in pixels of the longer side (default 1600).
    pub max_size: Option<u32>,
}

impl ScreenshotArgs {
    pub fn to_request(&self) -> Result<Request, ArgError> {
        if self.max_size == Some(0) {
            return Err("`max_size` must be > 0".into());
        }
        Ok(Request::Screenshot {
            ids: ids(&self.ids),
            max_size: self.max_size,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_needs_exactly_one_source() {
        let none = AddImageArgs::default();
        assert!(none.to_request().is_err());
        let two = AddImageArgs {
            path: Some("/a.png".into()),
            url: Some("https://x/y.png".into()),
            ..Default::default()
        };
        assert!(two.to_request().is_err());
        let blank_ignored = AddImageArgs {
            path: Some("/a.png".into()),
            url: Some("  ".into()),
            ..Default::default()
        };
        assert_eq!(
            blank_ignored.to_request().unwrap(),
            Request::AddImage {
                source: ImageSource::Path("/a.png".into()),
                at: None,
                name: None,
            }
        );
    }

    #[test]
    fn image_name_is_passed_on_and_validated() {
        let named = AddImageArgs {
            base64: Some("AAAA".into()),
            name: Some("forest.jpg".into()),
            ..Default::default()
        };
        assert_eq!(
            named.to_request().unwrap(),
            Request::AddImage {
                source: ImageSource::Base64("AAAA".into()),
                at: None,
                name: Some("forest.jpg".into()),
            }
        );
        for bad in ["", "  ", "a/b.png", "..", "x\ny.png"] {
            let a = AddImageArgs {
                path: Some("/a.png".into()),
                name: Some(bad.into()),
                ..Default::default()
            };
            assert!(a.to_request().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn image_sources_and_position() {
        let url = AddImageArgs {
            url: Some("https://x/y.png".into()),
            x: Some(10.0),
            y: Some(-5.0),
            ..Default::default()
        };
        assert_eq!(
            url.to_request().unwrap(),
            Request::AddImage {
                source: ImageSource::Url("https://x/y.png".into()),
                at: Some(Vec2::new(10.0, -5.0)),
                name: None,
            }
        );
        let b64 = AddImageArgs {
            base64: Some("AAAA".into()),
            ..Default::default()
        };
        assert_eq!(
            b64.to_request().unwrap(),
            Request::AddImage {
                source: ImageSource::Base64("AAAA".into()),
                at: None,
                name: None,
            }
        );
        let only_x = AddImageArgs {
            base64: Some("AAAA".into()),
            x: Some(1.0),
            ..Default::default()
        };
        assert!(only_x.to_request().is_err());
        let relative = AddImageArgs {
            path: Some("a.png".into()),
            ..Default::default()
        };
        assert!(relative.to_request().is_err());
        let ftp = AddImageArgs {
            url: Some("ftp://x".into()),
            ..Default::default()
        };
        assert!(ftp.to_request().is_err());
    }

    #[test]
    fn note_mapping_and_validation() {
        let a = AddNoteArgs {
            text: "hello".into(),
            x: Some(1.0),
            y: Some(2.0),
            font_size: Some(24.0),
            width: None,
        };
        assert_eq!(
            a.to_request().unwrap(),
            Request::AddNote {
                text: "hello".into(),
                at: Some(Vec2::new(1.0, 2.0)),
                font_size: Some(24.0),
                width: None
            }
        );
        assert!(AddNoteArgs::default().to_request().is_err());
        let bad_size = AddNoteArgs {
            text: "x".into(),
            font_size: Some(0.0),
            ..Default::default()
        };
        assert!(bad_size.to_request().is_err());
    }

    #[test]
    fn frame_needs_around_or_full_rect() {
        assert!(AddFrameArgs::default().to_request().is_err());
        let partial = AddFrameArgs {
            x: Some(0.0),
            y: Some(0.0),
            width: Some(10.0),
            ..Default::default()
        };
        assert!(partial.to_request().is_err());
        let both = AddFrameArgs {
            around: vec![1],
            x: Some(0.0),
            ..Default::default()
        };
        assert!(both.to_request().is_err());
        let zero = AddFrameArgs {
            x: Some(0.0),
            y: Some(0.0),
            width: Some(0.0),
            height: Some(10.0),
            ..Default::default()
        };
        assert!(zero.to_request().is_err());

        let around = AddFrameArgs {
            title: "Refs".into(),
            around: vec![3, 4],
            ..Default::default()
        };
        assert_eq!(
            around.to_request().unwrap(),
            Request::AddFrame {
                rect: None,
                around: vec![ItemId(3), ItemId(4)],
                title: "Refs".into()
            }
        );
        let rect = AddFrameArgs {
            x: Some(10.0),
            y: Some(20.0),
            width: Some(100.0),
            height: Some(50.0),
            ..Default::default()
        };
        assert_eq!(
            rect.to_request().unwrap(),
            Request::AddFrame {
                rect: Some(Rect::from_origin_size(
                    Vec2::new(10.0, 20.0),
                    Vec2::new(100.0, 50.0)
                )),
                around: vec![],
                title: String::new()
            }
        );
    }

    #[test]
    fn arrow_needs_length() {
        let zero = AddArrowArgs {
            from_x: 1.0,
            from_y: 1.0,
            to_x: 1.0,
            to_y: 1.0,
        };
        assert!(zero.to_request().is_err());
        let nan = AddArrowArgs {
            from_x: f64::NAN,
            ..Default::default()
        };
        assert!(nan.to_request().is_err());
        let ok = AddArrowArgs {
            to_x: 5.0,
            ..Default::default()
        };
        assert_eq!(
            ok.to_request().unwrap(),
            Request::AddArrow {
                from: Vec2::new(0.0, 0.0),
                to: Vec2::new(5.0, 0.0)
            }
        );
    }

    #[test]
    fn ids_required_where_needed() {
        assert!(get_elements(&IdsArgs::default()).is_err());
        assert!(delete_elements(&IdsArgs::default()).is_err());
        assert!(MoveElementsArgs::default().to_request().is_err());
        assert_eq!(
            delete_elements(&IdsArgs { ids: vec![7] }).unwrap(),
            Request::DeleteItems {
                ids: vec![ItemId(7)]
            }
        );
        assert_eq!(
            MoveElementsArgs {
                ids: vec![1, 2],
                dx: 5.0,
                dy: -3.0
            }
            .to_request()
            .unwrap(),
            Request::MoveItems {
                ids: vec![ItemId(1), ItemId(2)],
                delta: Vec2::new(5.0, -3.0)
            }
        );
        // Empty means "all" / "clear" for these.
        assert_eq!(
            select(&OptionalIdsArgs::default()),
            Request::SetSelection { ids: vec![] }
        );
        assert_eq!(
            arrange(&OptionalIdsArgs::default()),
            Request::Arrange { ids: vec![] }
        );
    }

    #[test]
    fn update_elements_parses_items() {
        let item = Item::note(ItemId(3), Vec2::new(1.0, 2.0), "hi", Vec2::new(100.0, 40.0));
        let ok = UpdateElementsArgs {
            elements: vec![serde_json::to_value(&item).unwrap()],
        };
        assert_eq!(
            ok.to_request().unwrap(),
            Request::UpdateItems { items: vec![item] }
        );
        let bad = UpdateElementsArgs {
            elements: vec![serde_json::json!({"id": 1})],
        };
        let err = bad.to_request().unwrap_err();
        assert!(err.contains("elements[0]"), "{err}");
        assert!(UpdateElementsArgs::default().to_request().is_err());
    }

    #[test]
    fn file_paths_must_be_absolute() {
        assert!(
            OpenBoardArgs {
                path: "b.shref".into(),
                discard_unsaved: false
            }
            .to_request()
            .is_err()
        );
        assert_eq!(
            SaveBoardArgs { path: None }.to_request().unwrap(),
            Request::Save { path: None }
        );
        assert!(
            ExportPngArgs {
                path: "out.png".into(),
                ids: vec![]
            }
            .to_request()
            .is_err()
        );
        assert!(
            ScreenshotArgs {
                ids: vec![],
                max_size: Some(0)
            }
            .to_request()
            .is_err()
        );
    }
}
