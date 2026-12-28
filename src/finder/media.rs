use super::{disk::Disk, file::Handle, serve};
use crate::{fs::Entry, i18n as msg, remote::Remote};
use anyhow::{ensure, Result};
use dav_server::{
    davpath::DavPath,
    fs::{
        DavDirEntry, DavFile, DavFileSystem, DavMetaData, FsError, FsFuture, FsStream, OpenOptions,
        ReadDirMeta,
    },
    DavHandler, DavMethod, DavMethodSet,
};
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;

// AVPlayer may seek to the end for metadata before reading the first frame.
// Reuse Finder's seekable file handle and HTTP range support, without mounting
// storage, enumerating other directories, or passing the device path to the player.
#[derive(Clone)]
struct MediaFile {
    disk: Disk,
    path: PathBuf,
    entry: Entry,
    route: String,
}

pub async fn media_url(
    remote: Remote,
    path: PathBuf,
    entry: Entry,
    stop: CancellationToken,
) -> Result<String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    ensure!(
        !entry.is_link
            && !entry.is_dir
            && !ext.is_empty()
            && ext.bytes().all(|b| b.is_ascii_alphanumeric()),
        msg::preview_file_only()
    );
    let filename = format!("media.{}", ext.to_ascii_lowercase());
    let file = MediaFile {
        disk: Disk::new(remote),
        path,
        entry,
        route: format!("/{filename}"),
    };
    let mut methods = DavMethodSet::none();
    methods.add(DavMethod::Get);
    methods.add(DavMethod::Head);
    let config = DavHandler::builder()
        .filesystem(Box::new(file))
        .methods(methods);
    serve(config, &filename, stop).await
}

impl DavFileSystem for MediaFile {
    fn open<'a>(
        &'a self,
        path: &'a DavPath,
        options: OpenOptions,
    ) -> FsFuture<'a, Box<dyn DavFile>> {
        Box::pin(async move {
            if path.as_bytes() != self.route.as_bytes() || options.write || !options.read {
                return Err(FsError::Forbidden);
            }
            let handle = Handle::open(
                self.disk.clone(),
                self.path.clone(),
                Some(self.entry.clone()),
                options,
            )
            .await?;
            Ok(Box::new(handle) as Box<dyn DavFile>)
        })
    }

    fn metadata<'a>(&'a self, path: &'a DavPath) -> FsFuture<'a, Box<dyn DavMetaData>> {
        Box::pin(async move {
            if path.as_bytes() != self.route.as_bytes() {
                return Err(FsError::NotFound);
            }
            Ok(Box::new(self.entry.clone()) as Box<dyn DavMetaData>)
        })
    }

    fn symlink_metadata<'a>(&'a self, path: &'a DavPath) -> FsFuture<'a, Box<dyn DavMetaData>> {
        self.metadata(path)
    }

    fn read_dir<'a>(
        &'a self,
        _: &'a DavPath,
        _: ReadDirMeta,
    ) -> FsFuture<'a, FsStream<Box<dyn DavDirEntry>>> {
        Box::pin(async { Err(FsError::Forbidden) })
    }
}
