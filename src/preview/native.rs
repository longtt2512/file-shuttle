//! AppKit views live on the UI thread. The background loader only returns
//! local files and loopback URLs, never an Objective-C object.
use super::{Kind, Resource};
use crate::{fs, i18n as msg};
use anyhow::{bail, ensure, Context, Result};
use objc2::{rc::Retained, runtime::ProtocolObject, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::NSView;
use objc2_av_foundation::{AVPlayer, AVPlayerItemStatus, AVPlayerStatus};
use objc2_av_kit::{AVPlayerView, AVPlayerViewControlsStyle};
use objc2_core_foundation::CFURL;
use objc2_core_graphics::CGPDFDocument;
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_image_io::CGImageSource;
use objc2_quick_look_ui::{QLPreviewView, QLPreviewViewStyle};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub(super) fn check_document(path: &Path, kind: Kind) -> Result<()> {
    let url = CFURL::from_file_path(path).context(msg::invalid_name())?;
    let readable = match kind {
        Kind::Image => {
            // SAFETY: ImageIO receives a live file URL with default options.
            // Only inspect the source, never decode full-size pixels here.
            unsafe { CGImageSource::with_url(&url, None).is_some_and(|image| image.count() > 0) }
        }
        Kind::Pdf => CGPDFDocument::with_url(Some(&url)).is_some(),
        _ => true,
    };
    ensure!(readable, msg::preview_invalid());
    Ok(())
}

pub enum NativeView {
    Document(Retained<QLPreviewView>),
    Media {
        view: Retained<AVPlayerView>,
        player: Retained<AVPlayer>,
        started: Instant,
    },
}

impl Resource {
    pub(super) fn file_path(&self) -> Result<&Path> {
        match self {
            Self::Local(path) => Ok(path),
            Self::Cached(path) => Ok(path.as_ref()),
            Self::Stream(_) => bail!(msg::preview_file_only()),
        }
    }

    fn url(&self) -> Result<Retained<NSURL>> {
        if let Self::Stream(url) = self {
            return NSURL::URLWithString(&NSString::from_str(url))
                .context(msg::preview_view_error());
        }
        let path = NSString::from_str(fs::text(self.file_path()?)?);
        Ok(NSURL::fileURLWithPath_isDirectory(&path, false))
    }
}

impl NativeView {
    pub fn show(
        slot: &mut Option<Self>,
        frame: &eframe::Frame,
        ctx: &egui::Context,
        area: egui::Rect,
        resource: &Resource,
        kind: Kind,
    ) -> Result<()> {
        let mtm = MainThreadMarker::new().context(msg::preview_view_error())?;
        let RawWindowHandle::AppKit(handle) = frame.window_handle()?.as_raw() else {
            bail!(msg::preview_view_error());
        };
        // SAFETY: the frame owns this AppKit NSView for the duration of this
        // call, on the main thread. No borrowed pointer is stored in the app.
        let parent = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let scale = f64::from(ctx.zoom_factor());
        let top = f64::from(area.top()) * scale;
        let height = f64::from(area.height()) * scale;
        let y = if parent.isFlipped() {
            top
        } else {
            parent.bounds().size.height - top - height
        };
        let bounds = NSRect::new(
            NSPoint::new(f64::from(area.left()) * scale, y),
            NSSize::new(f64::from(area.width()) * scale, height),
        );
        if slot.is_none() {
            let url = resource.url()?;
            let native = if kind.media() {
                // SAFETY: create and configure AVKit on the main thread. AVPlayer
                // retains its source, and is paused and detached when we close.
                unsafe {
                    let view = AVPlayerView::initWithFrame(AVPlayerView::alloc(mtm), bounds);
                    let player = AVPlayer::playerWithURL(&url, mtm);
                    player.setAllowsExternalPlayback(false);
                    view.setControlsStyle(AVPlayerViewControlsStyle::Inline);
                    view.setShowsSharingServiceButton(false);
                    view.setShowsFullScreenToggleButton(false);
                    view.setPlayer(Some(&player));
                    Self::Media {
                        view,
                        player,
                        started: Instant::now(),
                    }
                }
            } else {
                // SAFETY: NSURL implements QLPreviewItem. Quick Look loads it
                // asynchronously, and our owner keeps any TempPath alive.
                unsafe {
                    let view = QLPreviewView::initWithFrame_style(
                        QLPreviewView::alloc(mtm),
                        bounds,
                        QLPreviewViewStyle::Normal,
                    )
                    .context(msg::preview_view_error())?;
                    view.setShouldCloseWithWindow(false);
                    view.setAutostarts(false);
                    view.setPreviewItem(Some(ProtocolObject::from_ref(&*url)));
                    Self::Document(view)
                }
            };
            native.view().setWantsLayer(true);
            parent.addSubview(native.view());
            *slot = Some(native);
        }
        if let Some(native) = slot {
            let view = native.view();
            if view.frame() != bounds {
                view.setFrame(bounds);
            }
            if view.isHidden() {
                view.setHidden(false);
            }
            if let Self::Media {
                player, started, ..
            } = native
            {
                // SAFETY: only query our retained player on the UI thread.
                let status = unsafe {
                    ensure!(
                        player.status() != AVPlayerStatus::Failed,
                        msg::preview_media_error()
                    );
                    player
                        .currentItem()
                        .context(msg::preview_media_error())?
                        .status()
                };
                ensure!(
                    status != AVPlayerItemStatus::Failed,
                    msg::preview_media_error()
                );
                if status == AVPlayerItemStatus::Unknown {
                    ensure!(
                        started.elapsed() < Duration::from_secs(45),
                        msg::preview_timeout()
                    );
                    ctx.request_repaint_after(Duration::from_millis(200));
                }
            }
        }
        Ok(())
    }

    // AppKit subviews otherwise paint over egui's menus and dialogs.
    pub fn hide(&self) {
        self.view().setHidden(true);
    }

    fn view(&self) -> &NSView {
        match self {
            Self::Document(view) => view,
            Self::Media { view, .. } => view,
        }
    }
}

impl Drop for NativeView {
    fn drop(&mut self) {
        // SAFETY: these views are main-thread-only and retained until this
        // destructor completes. QLPreviewView must receive close exactly once.
        unsafe {
            match self {
                Self::Document(view) => view.close(),
                Self::Media { player, view, .. } => {
                    player.pause();
                    view.setPlayer(None);
                    player.replaceCurrentItemWithPlayerItem(None);
                }
            }
        }
        self.view().removeFromSuperview();
    }
}
