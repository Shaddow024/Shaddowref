//! Getting images onto the board: command-line files, drag-and-drop, clipboard, file dialog.
//!
//! Drops and pastes share one pipeline:
//! 1. [`gather`] reads every supported format the source offers (file list, raw image
//!    bytes, text). For drops this happens before `Drop::finish`.
//! 2. [`resolve`] tries them in order (local files → raw image bytes → URLs found
//!    in files/text) and stops at the first strategy that yields images.
//!
//! Run with `RUST_LOG=shaddowref=debug` to see what each drop/paste offers (the "DnD inspector").

pub mod decode;
pub mod dnd;
pub mod fetch;
pub mod payload;

use crate::canvas::CanvasWidget;
use anyhow::{Context as _, bail};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4 as gtk;
use payload::Target;
use shaddowref_core::board::AssetId;
use shaddowref_core::config::ImportConfig;
use shaddowref_core::format::AssetBytes;
use std::path::Path;
use std::time::Duration;

/// Cap for text payloads read from drops / the clipboard.
const MAX_TEXT_BYTES: usize = 10 * 1024 * 1024;

/// A decoded image ready to become a texture. Built on a worker thread.
pub struct LoadedImage {
    pub asset: AssetId,
    /// Original file bytes (saved into `.shref` boards unchanged).
    pub bytes: AssetBytes,
    pub decoded: decode::DecodedImage,
    /// The file name it came from (`ImageData::name`), if known: see [`payload::target_name`].
    pub name: Option<String>,
}

impl LoadedImage {
    /// Native pixel size.
    pub fn size(&self) -> shaddowref_core::geometry::Vec2 {
        shaddowref_core::geometry::Vec2::new(self.decoded.width as f64, self.decoded.height as f64)
    }

    pub fn texture(&self) -> gdk::Texture {
        texture(&self.decoded)
    }
}

/// Upload decoded pixels as a GDK texture, taking ownership of the buffer (no copy).
pub fn texture_owned(d: decode::DecodedImage) -> gdk::Texture {
    let (w, h) = (d.width, d.height);
    gdk::MemoryTexture::new(
        w as i32,
        h as i32,
        gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from_owned(d.rgba),
        w as usize * 4,
    )
    .upcast()
}

/// Upload decoded pixels as a GDK texture (copies the buffer).
pub fn texture(d: &decode::DecodedImage) -> gdk::Texture {
    gdk::MemoryTexture::new(
        d.width as i32,
        d.height as i32,
        gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from(&d.rgba),
        d.width as usize * 4,
    )
    .upcast()
}

fn decode_bytes(
    bytes: Vec<u8>,
    name: Option<String>,
    cfg: &ImportConfig,
) -> anyhow::Result<LoadedImage> {
    let decoded = decode::decode(&bytes, cfg.max_image_dimension)?;
    Ok(LoadedImage {
        asset: AssetId::from_bytes(&bytes),
        bytes: bytes.into(),
        decoded,
        name,
    })
}

/// Fetch and decode one target. Blocking: run on a worker thread.
fn load_target(target: &Target, cfg: &ImportConfig) -> anyhow::Result<LoadedImage> {
    let bytes = match target {
        Target::Http(url) => fetch::download(
            url,
            Duration::from_secs(cfg.download_timeout_secs),
            fetch::MAX_DOWNLOAD_BYTES,
        )?,
        Target::FileUri(uri) => gio::File::for_uri(uri)
            .load_contents(gio::Cancellable::NONE)?
            .0
            .to_vec(),
        Target::Data(bytes) => bytes.clone(),
    };
    decode_bytes(bytes, payload::target_name(target), cfg)
}

fn describe(target: &Target) -> String {
    match target {
        Target::Http(u) | Target::FileUri(u) => u.clone(),
        Target::Data(b) => format!("data URI ({} bytes)", b.len()),
    }
}

/// Load all targets concurrently on worker threads; results keep the input order.
/// Failures are logged and skipped.
async fn load_targets(targets: Vec<Target>, cfg: &ImportConfig) -> Vec<LoadedImage> {
    let handles: Vec<_> = targets
        .into_iter()
        .map(|t| {
            let cfg = cfg.clone();
            let name = describe(&t);
            (name, gio::spawn_blocking(move || load_target(&t, &cfg)))
        })
        .collect();
    let mut out = Vec::new();
    for (name, handle) in handles {
        match handle.await {
            Ok(Ok(img)) => out.push(img),
            Ok(Err(e)) => tracing::warn!("could not load {name}: {e:#}"),
            Err(_) => tracing::error!("loader panicked on {name}"),
        }
    }
    out
}

/// Something that offers data in several formats: a drop or the clipboard.
pub enum Provider {
    Drop(gdk::Drop),
    Clipboard(gdk::Clipboard),
}

impl Provider {
    fn formats(&self) -> gdk::ContentFormats {
        match self {
            Provider::Drop(d) => d.formats(),
            Provider::Clipboard(c) => c.formats(),
        }
    }

    async fn read_bytes(&self, mime: &str, limit: usize) -> anyhow::Result<Vec<u8>> {
        let (stream, _) = match self {
            Provider::Drop(d) => d.read_future(&[mime], glib::Priority::DEFAULT).await?,
            Provider::Clipboard(c) => c.read_future(&[mime], glib::Priority::DEFAULT).await?,
        };
        let mut out = Vec::new();
        loop {
            let chunk = stream
                .read_bytes_future(64 * 1024, glib::Priority::DEFAULT)
                .await?;
            if chunk.is_empty() {
                break;
            }
            out.extend_from_slice(&chunk);
            if out.len() > limit {
                bail!("{mime} payload larger than {limit} bytes");
            }
        }
        Ok(out)
    }

    /// Read a file list. GTK converts `text/uri-list` and the Flatpak document
    /// portal formats (`application/vnd.portal.*`) into host-accessible files.
    async fn read_files(&self) -> anyhow::Result<Vec<gio::File>> {
        let ty = gdk::FileList::static_type();
        let value = match self {
            Provider::Drop(d) => d.read_value_future(ty, glib::Priority::DEFAULT).await?,
            Provider::Clipboard(c) => c.read_value_future(ty, glib::Priority::DEFAULT).await?,
        };
        let list = value
            .get::<gdk::FileList>()
            .context("value is not a file list")?;
        Ok(list.files())
    }
}

/// Raw payloads read from a provider.
#[derive(Default)]
pub struct Payloads {
    files: Vec<gio::File>,
    image: Option<(&'static str, Vec<u8>)>,
    texts: Vec<(&'static str, String)>,
}

impl Payloads {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.image.is_none() && self.texts.is_empty()
    }
}

/// Whether `formats` contains anything we could import from.
pub fn supported(formats: &gdk::ContentFormats) -> bool {
    let mimes = formats.mime_types();
    let offered: Vec<&str> = mimes.iter().map(|m| m.as_str()).collect();
    can_read_files(formats)
        || payload::pick_image_mime(&offered).is_some()
        || !payload::text_mimes_offered(&offered).is_empty()
}

fn can_read_files(formats: &gdk::ContentFormats) -> bool {
    formats
        .clone()
        .union_deserialize_types()
        .contains_type(gdk::FileList::static_type())
}

/// Read every format we might use. Errors on individual formats are logged and skipped.
pub async fn gather(provider: &Provider) -> Payloads {
    let formats = provider.formats();
    let mimes = formats.mime_types();
    let offered: Vec<&str> = mimes.iter().map(|m| m.as_str()).collect();
    tracing::debug!(mime_types = ?offered, gtypes = ?formats.types(), "import source offers");

    let mut p = Payloads::default();
    if can_read_files(&formats) {
        match provider.read_files().await {
            Ok(files) => p.files = files,
            Err(e) => tracing::debug!("reading file list failed: {e:#}"),
        }
    }
    if let Some(mime) = payload::pick_image_mime(&offered) {
        match provider
            .read_bytes(mime, fetch::MAX_DOWNLOAD_BYTES as usize)
            .await
        {
            Ok(bytes) => p.image = Some((mime, bytes)),
            Err(e) => tracing::debug!("reading {mime} failed: {e:#}"),
        }
    }
    for mime in payload::text_mimes_offered(&offered) {
        match provider.read_bytes(mime, MAX_TEXT_BYTES).await {
            Ok(bytes) => p.texts.push((mime, payload::decode_text(mime, &bytes))),
            Err(e) => tracing::debug!("reading {mime} failed: {e:#}"),
        }
    }
    tracing::debug!(
        files = ?p.files.iter().map(|f| f.uri().to_string()).collect::<Vec<_>>(),
        image = ?p.image.as_ref().map(|(m, b)| (*m, b.len())),
        texts = ?p.texts,
        "gathered payloads"
    );
    p
}

/// Turn payloads into images, trying strategies in order of speed and reliability.
pub async fn resolve(p: Payloads, cfg: &ImportConfig) -> Vec<LoadedImage> {
    // Split the file list: local files are instant, remote URIs need downloading.
    let (local, remote): (Vec<Target>, Vec<Target>) = p
        .files
        .iter()
        .filter_map(|f| payload::classify(&f.uri()))
        .partition(|t| matches!(t, Target::FileUri(_)));

    if !local.is_empty() {
        let imgs = load_targets(local, cfg).await;
        if !imgs.is_empty() {
            tracing::info!("imported {} local file(s)", imgs.len());
            return imgs;
        }
    }

    if let Some((mime, bytes)) = p.image {
        let cfg2 = cfg.clone();
        // Raw image data carries no file name.
        match gio::spawn_blocking(move || decode_bytes(bytes, None, &cfg2)).await {
            Ok(Ok(img)) => {
                tracing::info!("imported raw {mime} data");
                return vec![img];
            }
            Ok(Err(e)) => tracing::debug!("raw {mime} did not decode: {e:#}"),
            Err(_) => tracing::error!("decoder panicked on raw {mime}"),
        }
    }

    if !remote.is_empty() {
        let imgs = load_targets(remote, cfg).await;
        if !imgs.is_empty() {
            tracing::info!("imported {} remote file(s)", imgs.len());
            return imgs;
        }
    }

    for (mime, text) in &p.texts {
        let targets: Vec<Target> = payload::extract_urls(mime, text)
            .iter()
            .filter_map(|u| payload::classify(u))
            .collect();
        if targets.is_empty() {
            continue;
        }
        let imgs = load_targets(targets, cfg).await;
        if !imgs.is_empty() {
            tracing::info!("imported {} image(s) via {mime}", imgs.len());
            return imgs;
        }
    }

    tracing::warn!(
        "nothing importable in this drop/paste (run with RUST_LOG=shaddowref=debug for details)"
    );
    Vec::new()
}

/// One image to load by an explicit request (IPC), as opposed to a drop or paste.
pub enum Source {
    /// A local file (absolute path).
    Path(std::path::PathBuf),
    /// An `http(s)://`, `file://` or `data:image/…;base64,` URL.
    Url(String),
    /// Base64-encoded file bytes (whitespace is ignored).
    Base64(String),
}

/// Why a [`Source`] couldn't be loaded.
#[derive(Debug)]
pub enum SourceError {
    /// The request itself is unusable (unsupported URL scheme, bad base64, relative path).
    Invalid(String),
    /// The local file doesn't exist.
    NotFound(String),
    /// Reading, downloading or decoding failed.
    Failed(anyhow::Error),
}

impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SourceError::Invalid(m) | SourceError::NotFound(m) => f.write_str(m),
            SourceError::Failed(e) => write!(f, "{e:#}"),
        }
    }
}

fn load_source_blocking(source: Source, cfg: &ImportConfig) -> Result<LoadedImage, SourceError> {
    use base64::Engine as _;
    let (bytes, name) = match source {
        Source::Path(path) => {
            if !path.is_absolute() {
                return Err(SourceError::Invalid(format!(
                    "image path must be absolute: {}",
                    path.display()
                )));
            }
            match std::fs::read(&path) {
                Ok(b) => (b, payload::path_name(&path)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(SourceError::NotFound(format!(
                        "no such file: {}",
                        path.display()
                    )));
                }
                Err(e) => {
                    return Err(SourceError::Failed(
                        anyhow::Error::new(e).context(format!("reading {}", path.display())),
                    ));
                }
            }
        }
        Source::Url(url) => {
            let target = payload::classify(&url).ok_or_else(|| {
                SourceError::Invalid(format!(
                    "unsupported URL (use http(s)://, file:// or data:image/…;base64,): {url}"
                ))
            })?;
            return load_target(&target, cfg).map_err(SourceError::Failed);
        }
        Source::Base64(data) => {
            let compact: String = data.chars().filter(|c| !c.is_ascii_whitespace()).collect();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(compact)
                .map_err(|e| SourceError::Invalid(format!("invalid base64: {e}")))?;
            (bytes, None)
        }
    };
    decode_bytes(bytes, name, cfg).map_err(SourceError::Failed)
}

/// Load and decode one image on a worker thread (never blocks the UI thread).
pub async fn load_source(source: Source, cfg: &ImportConfig) -> Result<LoadedImage, SourceError> {
    let cfg = cfg.clone();
    gio::spawn_blocking(move || load_source_blocking(source, &cfg))
        .await
        .unwrap_or_else(|_| {
            Err(SourceError::Failed(anyhow::anyhow!(
                "the loader thread panicked"
            )))
        })
}

/// Paste from the clipboard, centered on the pointer (or the view center).
pub fn paste(canvas: &CanvasWidget) {
    let clipboard = canvas.clipboard();
    let cfg = canvas.config().import;
    let canvas = canvas.clone();
    let at = canvas.screen_to_world(canvas.zoom_anchor());
    let placeholder = canvas.add_placeholder(at);
    let generation = canvas.generation();
    glib::spawn_future_local(async move {
        let provider = Provider::Clipboard(clipboard);
        let payloads = gather(&provider).await;
        let imgs = resolve(payloads, &cfg).await;
        canvas.remove_placeholder(placeholder);
        canvas.add_images_at(&imgs, at, generation);
    });
}

/// Show a file dialog and import the chosen images at the view center.
pub fn open_dialog(canvas: &CanvasWidget) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("Images"));
    for mime in payload::IMAGE_MIMES {
        filter.add_mime_type(mime);
    }
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    let window = canvas.root().and_downcast::<gtk::Window>();
    let canvas = canvas.clone();
    let generation = canvas.generation();
    let home = std::env::var_os("HOME");
    let configured = canvas.config().import.default_folder_path(home.as_deref());
    glib::spawn_future_local(async move {
        // Start in the remembered folder, else the configured default.
        let initial =
            crate::ui_state::initial_folder(|s| s.last_import_dir.clone(), configured).await;
        let dialog = gtk::FileDialog::builder()
            .title("Import images")
            .modal(true)
            .filters(&filters)
            .default_filter(&filter)
            .build();
        dialog.set_initial_folder(initial.as_ref());
        let chosen: Vec<gio::File> = match dialog.open_multiple_future(window.as_ref()).await {
            Ok(model) => model.iter::<gio::File>().filter_map(Result::ok).collect(),
            Err(e) => {
                tracing::debug!("file dialog closed: {e}");
                return;
            }
        };
        if let Some(dir) = chosen
            .first()
            .and_then(|f| f.path())
            .and_then(|p| p.parent().map(Path::to_path_buf))
        {
            crate::ui_state::update(move |s| s.last_import_dir = Some(dir));
        }
        let files = chosen
            .iter()
            .map(|f| Target::FileUri(f.uri().to_string()))
            .collect();
        let at = canvas.screen_to_world(canvas.viewport() / 2.0);
        let placeholder = canvas.add_placeholder(at);
        let imgs = load_targets(files, &canvas.config().import).await;
        canvas.remove_placeholder(placeholder);
        canvas.add_images_at(&imgs, at, generation);
    });
}

/// Load files given on the command line, append them to the right of the board, then frame all.
pub fn load_files(canvas: &CanvasWidget, files: Vec<gio::File>) {
    let cfg = canvas.config().import;
    let canvas = canvas.clone();
    let generation = canvas.generation();
    glib::spawn_future_local(async move {
        let targets = files
            .iter()
            .map(|f| Target::FileUri(f.uri().to_string()))
            .collect();
        let imgs = load_targets(targets, &cfg).await;
        canvas.append_images(&imgs, generation);
        if !imgs.is_empty() {
            canvas.frame_all();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;

    fn png() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn load(source: Source) -> Result<LoadedImage, SourceError> {
        load_source_blocking(source, &ImportConfig::default())
    }

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn loads_base64_with_whitespace() {
        let data = b64(&png());
        let spaced = format!("{}\n {}", &data[..10], &data[10..]);
        let img = load(Source::Base64(spaced)).unwrap();
        assert_eq!((img.decoded.width, img.decoded.height), (3, 2));
        assert_eq!(img.asset, AssetId::from_bytes(&png()));
        assert_eq!(img.name, None);
    }

    #[test]
    fn loads_data_urls_and_files() {
        let data = b64(&png());
        let from_data = load(Source::Url(format!("data:image/png;base64,{data}"))).unwrap();
        assert_eq!(from_data.name, None);

        let file_name = format!("shref-import-{}.png", std::process::id());
        let path = std::env::temp_dir().join(&file_name);
        std::fs::write(&path, png()).unwrap();
        let from_path = load(Source::Path(path.clone())).unwrap();
        assert_eq!(from_path.name.as_deref(), Some(file_name.as_str()));
        let uri = gio::File::for_path(&path).uri().to_string();
        let from_uri = load(Source::Url(uri)).unwrap();
        assert_eq!(from_uri.name.as_deref(), Some(file_name.as_str()));
        let _ = std::fs::remove_file(&path);
        assert!(matches!(
            load(Source::Path(path)),
            Err(SourceError::NotFound(_))
        ));
    }

    #[test]
    fn rejects_bad_sources() {
        assert!(matches!(
            load(Source::Path("rel/a.png".into())),
            Err(SourceError::Invalid(_))
        ));
        assert!(matches!(
            load(Source::Url("ftp://x/a.png".into())),
            Err(SourceError::Invalid(_))
        ));
        assert!(matches!(
            load(Source::Base64("***".into())),
            Err(SourceError::Invalid(_))
        ));
        assert!(matches!(
            load(Source::Base64(b64(b"hello"))),
            Err(SourceError::Failed(_))
        ));
    }
}
