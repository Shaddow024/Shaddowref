//! The `gdk::ContentProvider` behind a drag out of the canvas. It advertises its formats
//! when the drag starts but produces nothing until a drop target asks for one (see the
//! `drag_out` module docs).

use crate::canvas::CanvasWidget;
use gtk::{gdk, gio, glib, prelude::*, subclass::prelude::*};
use gtk4 as gtk;
use shaddowref_core::board::Item;
use shaddowref_core::format::{AssetBytes, sniff_extension};
use shaddowref_core::transfer;
use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

glib::wrapper! {
    pub struct DragContent(ObjectSubclass<imp::DragContent>)
        @extends gdk::ContentProvider;
}

/// Everything a drag needs, captured when it starts so later board changes don't matter.
pub struct Source {
    item: Item,
    canvas: glib::WeakRef<CanvasWidget>,
    /// Original bytes and their MIME type, for an unmodified image.
    original: Option<(&'static str, AssetBytes)>,
    /// Where the drag file goes; `None` without `$XDG_RUNTIME_DIR` (no file formats then).
    file: Option<PathBuf>,
    /// The MIME types served from the drag file (`text/uri-list`, the portal format, …).
    file_mimes: Vec<glib::GString>,
    formats: gdk::ContentFormats,
}

/// The drag file being produced (or done): finished when `done` is closed.
#[derive(Clone)]
pub struct FileJob {
    done: async_channel::Receiver<()>,
    result: Rc<OnceCell<Result<PathBuf, String>>>,
}

impl DragContent {
    /// Content for dragging image `item` out of `canvas`; `None` if it isn't an image.
    pub fn new(canvas: &CanvasWidget, item: &Item) -> Option<Self> {
        let img = item.as_image()?;
        let edited = transfer::original_asset(item).is_none();
        let bytes = canvas.asset_bytes(&img.asset);
        let ext = bytes.as_deref().map(sniff_extension);
        let original = match (&bytes, ext) {
            (Some(b), Some(ext)) if !edited => transfer::image_mime(ext).map(|m| (m, b.clone())),
            _ => None,
        };
        // An unmodified image shows its decoded texture; an edited one is rendered on demand.
        let texture = if edited {
            None
        } else {
            canvas.textures().get(&img.asset).cloned()
        };
        let file = drag_dir().and_then(|dir| {
            let f = transfer::drag_file(item, ext)?;
            Some(dir.join(f.key).join(f.name))
        });

        let file_mimes = if file.is_some() {
            gdk::ContentFormats::for_type(gdk::FileList::static_type())
                .union_serialize_mime_types()
                .mime_types()
        } else {
            Vec::new()
        };
        let texture_mimes = if edited || texture.is_some() {
            gdk::ContentFormats::for_type(gdk::Texture::static_type())
                .union_serialize_mime_types()
                .mime_types()
        } else {
            Vec::new()
        };
        // Files first (file managers, Blender), then the original bytes, then conversions.
        let mut builder = gdk::ContentFormats::builder();
        for mime in file_mimes.iter().map(|m| m.as_str()) {
            builder = builder.add_mime_type(mime);
        }
        if let Some((mime, _)) = original {
            builder = builder.add_mime_type(mime);
        }
        for mime in texture_mimes.iter().map(|m| m.as_str()) {
            builder = builder.add_mime_type(mime);
        }
        let formats = builder.build();
        if formats.mime_types().is_empty() {
            return None;
        }

        let obj: Self = glib::Object::new();
        let imp = obj.imp();
        imp.texture.replace(texture);
        let source = Source {
            item: item.clone(),
            canvas: canvas.downgrade(),
            original,
            file,
            file_mimes,
            formats,
        };
        if imp.source.set(source).is_err() {
            return None;
        }
        Some(obj)
    }

    fn source(&self) -> Result<&Source, glib::Error> {
        self.imp()
            .source
            .get()
            .ok_or_else(|| io_error("the drag has no content"))
    }

    /// Write `mime` to `stream` (called by GDK when a drop target asks for it).
    async fn write(
        &self,
        mime: &str,
        stream: &gio::OutputStream,
        priority: glib::Priority,
    ) -> Result<(), glib::Error> {
        let source = self.source()?;
        tracing::debug!("drag out: target asks for {mime}");
        if source.file_mimes.iter().any(|m| m == mime) {
            let path = self.ensure_file().await.map_err(|e| io_error(&e))?;
            let files = gdk::FileList::from_array(&[gio::File::for_path(path)]);
            return serialize(stream, mime, &files.to_value(), priority).await;
        }
        if let Some((original_mime, bytes)) = &source.original
            && *original_mime == mime
        {
            return stream
                .write_all_future(bytes.clone(), priority)
                .await
                .map(|_| ())
                .map_err(|(_, e)| e);
        }
        let texture = self.texture().map_err(|e| io_error(&e))?;
        serialize(stream, mime, &texture.to_value(), priority).await
    }

    /// The image as a texture: the decoded original, or the edited look rendered now (on
    /// the UI thread, like copy and export) and kept for the rest of the drag.
    fn texture(&self) -> Result<gdk::Texture, String> {
        let imp = self.imp();
        if let Some(texture) = imp.texture.borrow().as_ref() {
            return Ok(texture.clone());
        }
        let source = self.source().map_err(|e| e.to_string())?;
        let canvas = source
            .canvas
            .upgrade()
            .ok_or("the canvas is gone".to_owned())?;
        let texture = crate::features::copy::render(&canvas, std::slice::from_ref(&source.item))
            .map_err(|e| format!("could not render the image: {e:#}"))?;
        imp.texture.replace(Some(texture.clone()));
        Ok(texture)
    }

    /// The drag file, written on first request; later and concurrent requests share it.
    async fn ensure_file(&self) -> Result<PathBuf, String> {
        let job = {
            let mut slot = self.imp().file.borrow_mut();
            match slot.as_ref() {
                Some(job) => job.clone(),
                None => {
                    let job = self.start_file_job();
                    *slot = Some(job.clone());
                    job
                }
            }
        };
        // Closed (an error) once the job is done.
        let _ = job.done.recv().await;
        job.result
            .get()
            .cloned()
            .unwrap_or_else(|| Err("writing the drag file was interrupted".to_owned()))
    }

    fn start_file_job(&self) -> FileJob {
        let (tx, rx) = async_channel::bounded::<()>(1);
        let result = Rc::new(OnceCell::new());
        let job = FileJob {
            done: rx,
            result: result.clone(),
        };
        let obj = self.clone();
        glib::spawn_future_local(async move {
            let r = obj.produce_file().await;
            match &r {
                Ok(path) => tracing::debug!("drag out: file ready at {}", path.display()),
                Err(e) => tracing::warn!("drag out: {e}"),
            }
            let _ = result.set(r);
            drop(tx);
        });
        job
    }

    async fn produce_file(&self) -> Result<PathBuf, String> {
        let source = self.source().map_err(|e| e.to_string())?;
        let path = source.file.clone().ok_or("no drag directory")?;
        let write = match &source.original {
            Some((_, bytes)) => {
                let bytes = bytes.clone();
                let path = path.clone();
                gio::spawn_blocking(move || {
                    if !is_complete(&path, bytes.len()) {
                        write_atomic(&path, &bytes)?;
                    }
                    Ok(())
                })
            }
            None => {
                // An existing file is complete (it was renamed into place) and has this look.
                let texture = if path.exists() {
                    None
                } else {
                    Some(self.texture()?)
                };
                let path = path.clone();
                gio::spawn_blocking(move || match texture {
                    Some(texture) if !path.exists() => {
                        write_atomic(&path, &texture.save_to_png_bytes())
                    }
                    _ => Ok(()),
                })
            }
        };
        match write.await {
            Ok(Ok(())) => Ok(path),
            Ok(Err(e)) => Err(format!("could not write {}: {e}", path.display())),
            Err(_) => Err("the file writer panicked".to_owned()),
        }
    }
}

/// `$XDG_RUNTIME_DIR/shaddowref-drag`, or `None` without a runtime dir: never litter real disk.
fn drag_dir() -> Option<PathBuf> {
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    runtime
        .is_absolute()
        .then(|| runtime.join("shaddowref-drag"))
}

fn is_complete(path: &Path, len: usize) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == len as u64)
}

/// Write `bytes` to `path` via a uniquely named temp file + rename, creating its directory
/// (mode 0700) if needed. Concurrent writers never see a half-written file.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("the drag file has no directory"))?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{}-{n}.tmp", std::process::id()));
    let result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn io_error(message: &str) -> glib::Error {
    glib::Error::new(gio::IOErrorEnum::Failed, message)
}

/// `gdk_content_serialize_async` with an **interned** MIME type.
///
/// GDK's own serializers compare the MIME type by pointer against interned strings (the
/// texture serializer aborts with "code should not be reached" otherwise). GDK itself always
/// passes interned strings, but the MIME type reaching our provider is a copy, and
/// `gdk::content_serialize_future` copies it again, so it has to be interned here.
async fn serialize(
    stream: &gio::OutputStream,
    mime: &str,
    value: &glib::Value,
    priority: glib::Priority,
) -> Result<(), glib::Error> {
    use glib::translate::*;

    type Sender = async_channel::Sender<Result<(), glib::Error>>;

    unsafe extern "C" fn done(
        _source: *mut glib::gobject_ffi::GObject,
        result: *mut gio::ffi::GAsyncResult,
        data: glib::ffi::gpointer,
    ) {
        // SAFETY: `data` is the `Box<Sender>` leaked below; this callback runs exactly once.
        let tx = unsafe { Box::from_raw(data as *mut Sender) };
        let mut error = std::ptr::null_mut();
        // SAFETY: `result` is the result GIO hands to this callback.
        unsafe { gdk::ffi::gdk_content_serialize_finish(result, &mut error) };
        let result = if error.is_null() {
            Ok(())
        } else {
            // SAFETY: on failure `error` is a newly allocated GError we now own.
            Err(unsafe { from_glib_full(error) })
        };
        let _ = tx.try_send(result);
    }

    let (tx, rx) = async_channel::bounded(1);
    let data = Box::into_raw(Box::new(tx)) as glib::ffi::gpointer;
    let mime = std::ffi::CString::new(mime).map_err(|_| io_error("invalid MIME type"))?;
    // SAFETY: all pointers are valid for the call; GDK refs the stream and copies the value,
    // and `g_intern_string` returns a string that lives forever.
    unsafe {
        let interned = glib::ffi::g_intern_string(mime.as_ptr());
        gdk::ffi::gdk_content_serialize_async(
            stream.to_glib_none().0,
            interned,
            value.to_glib_none().0,
            priority.into_glib(),
            std::ptr::null_mut(),
            Some(done),
            data,
        );
    }
    rx.recv()
        .await
        .unwrap_or_else(|_| Err(io_error("serializing was interrupted")))
}

mod imp {
    use super::*;
    use std::cell::RefCell;
    use std::future::Future;
    use std::pin::Pin;

    #[derive(Default)]
    pub struct DragContent {
        pub source: OnceCell<Source>,
        /// The texture (original, or rendered once on demand).
        pub texture: RefCell<Option<gdk::Texture>>,
        /// The drag file job, started by the first request for a file format.
        pub file: RefCell<Option<FileJob>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DragContent {
        const NAME: &'static str = "ShaddowrefDragContent";
        type Type = super::DragContent;
        type ParentType = gdk::ContentProvider;
    }

    impl ObjectImpl for DragContent {}

    impl ContentProviderImpl for DragContent {
        fn formats(&self) -> gdk::ContentFormats {
            self.source
                .get()
                .map(|s| s.formats.clone())
                .unwrap_or_else(|| gdk::ContentFormats::new(&[]))
        }

        fn write_mime_type_future(
            &self,
            mime_type: &str,
            stream: &gio::OutputStream,
            io_priority: glib::Priority,
        ) -> Pin<Box<dyn Future<Output = Result<(), glib::Error>> + 'static>> {
            let obj = self.obj().clone();
            let mime = mime_type.to_owned();
            let stream = stream.clone();
            Box::pin(async move {
                let result = obj.write(&mime, &stream, io_priority).await;
                if let Err(e) = &result {
                    tracing::warn!("drag out: could not provide {mime}: {e}");
                }
                result
            })
        }
    }
}
