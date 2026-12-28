use crate::i18n as msg;
use crate::{adb, fs::{self, Entry}, mtp};
use anyhow::{bail, ensure, Context, Result};
use bytes::Bytes;
use mtp_rs::{DownloadPacing, FileDownload, MtpDevice, Storage};
use std::{fmt, path::{Path, PathBuf}, sync::Arc, time::Duration};
use tokio::{fs::File, io::{AsyncReadExt, AsyncWriteExt}, process::Child, time::timeout};
use uuid::Uuid;

const IO_WAIT: Duration = Duration::from_secs(45);
const CHUNK: usize = 256 * 1024;

#[derive(Clone)]
enum Backend {
    Adb(String),
    Mtp(MtpDevice, Arc<Storage>),
}

#[derive(Clone)]
pub struct Remote {
    pub root: PathBuf,
    pub total: u64,
    pub free: u64,
    pub writable: bool,
    backend: Backend,
}

impl fmt::Debug for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Remote").field("root", &self.root).field("label", &self.label()).finish()
    }
}

impl Remote {
    pub fn adb(serial: &str, root: PathBuf, (total, free): (u64, u64)) -> Self {
        Self { root, total, free, writable: true, backend: Backend::Adb(serial.to_owned()) }
    }

    pub fn mtp(device: MtpDevice, storage: Storage) -> Self {
        let info = storage.info();
        Self {
            root: "/".into(),
            total: info.total_capacity, free: info.free_space, writable: info.is_writable && device.supports_upload() && device.supports_rename(),
            backend: Backend::Mtp(device, Arc::new(storage)),
        }
    }

    pub fn label(&self) -> String {
        match &self.backend {
            Backend::Adb(_) if self.root.starts_with("/storage/emulated") => msg::internal_storage().into(),
            Backend::Adb(_) => msg::sd_card(self.root.display()),
            Backend::Mtp(_, storage) if storage.info().description.is_empty() => msg::mtp_storage().into(),
            Backend::Mtp(_, storage) => storage.info().description.clone(),
        }
    }

    pub fn id(&self) -> String {
        match &self.backend {
            Backend::Adb(_) => self.root.display().to_string(),
            Backend::Mtp(_, storage) => format!("mtp-{}", storage.id().0),
        }
    }

    pub async fn capacity(&self) -> Result<(u64,u64)> {
        match &self.backend {
            Backend::Adb(serial) => adb::capacity(serial, &self.root).await,
            Backend::Mtp(device, storage) => {
                let updated = timeout(IO_WAIT, device.storage(storage.id())).await
                    .context(msg::mtp_capacity_timeout())??;
                Ok((updated.info().total_capacity, updated.info().free_space))
            }
        }
    }

    fn check(&self, path: &Path, write: bool) -> Result<()> {
        ensure!(fs::within(&self.root, path), msg::outside_storage());
        if write {
            ensure!(self.writable, std::io::Error::new(std::io::ErrorKind::PermissionDenied, msg::storage_read_only()));
            ensure!(path != self.root, msg::cannot_change_root());
            fs::name(path)?;
        }
        Ok(())
    }

    pub async fn list(&self, path: &Path) -> Result<Vec<Entry>> {
        self.check(path, false)?;
        timeout(IO_WAIT, async {
            match &self.backend {
                Backend::Adb(serial) => adb::list(serial, path).await,
                Backend::Mtp(_, storage) => mtp::list(storage, path).await,
            }
        }).await.context(msg::listing_timeout())?
    }

    pub async fn metadata(&self, path: &Path) -> Result<Entry> {
        self.check(path, false)?;
        if path == self.root { return Ok(Entry::folder(self.label())); }
        match &self.backend {
            Backend::Adb(serial) => adb::metadata(serial, path).await,
            Backend::Mtp(_, storage) => timeout(IO_WAIT, mtp::metadata(storage, path))
                .await.context(msg::read_timeout())?,
        }
    }

    pub async fn mkdir(&self, path: &Path) -> Result<()> {
        self.check(path, true)?;
        match &self.backend {
            Backend::Adb(serial) => adb::mkdir(serial, path).await,
            Backend::Mtp(_, storage) => mtp::mkdir(storage, path).await,
        }
    }

    pub async fn remove(&self, path: &Path, dir: bool, recursive: bool) -> Result<()> {
        self.check(path, true)?;
        match &self.backend {
            Backend::Adb(serial) => adb::remove(serial, path, dir, recursive).await,
            Backend::Mtp(_, storage) => mtp::remove(storage, path, dir, recursive).await,
        }
    }

    pub async fn rename(&self, from: &Path, to: &Path, replace: bool) -> Result<()> {
        self.check(from, true)?;
        self.check(to, true)?;
        if from == to { return Ok(()); }
        ensure!(!to.starts_with(from), msg::recursive_move());
        match &self.backend {
            Backend::Adb(serial) => adb::rename(serial, from, to, replace).await,
            Backend::Mtp(_, storage) => mtp::rename(storage, from, to, replace).await,
        }
    }

    pub async fn reader(&self, path: &Path, offset: u64) -> Result<Reader> {
        // Text previews and media players often stop after a few bytes. Keep
        // each MTP request small so a seek can release the device promptly.
        self.open_reader(path, offset, DownloadPacing::FixedWindow(CHUNK as u32)).await
    }

    async fn open_reader(&self, path: &Path, offset: u64, pacing: DownloadPacing) -> Result<Reader> {
        self.check(path, false)?;
        ensure!(path != self.root && offset < u64::MAX, msg::invalid_position());
        match &self.backend {
            Backend::Adb(serial) => Ok(Reader::Adb(Some(adb::reader(serial, path, offset)?))),
            Backend::Mtp(_, storage) => {
                let stream = timeout(IO_WAIT, mtp::reader(storage, path, offset, pacing))
                    .await.context(msg::read_timeout())??;
                Ok(Reader::Mtp(Some(Box::new(stream)), Bytes::new()))
            }
        }
    }

    pub fn stage_for(&self, dest: &Path) -> PathBuf {
        // Some MTP implementations don't expose dot files, even after a successful upload.
        let prefix = if matches!(&self.backend, Backend::Mtp(..)) { "FS-" } else { ".file-shuttle-" };
        dest.with_file_name(format!("{prefix}{}.part", Uuid::new_v4()))
    }

    /// Write into a unique sibling and publish only after the transport confirms every byte.
    pub async fn upload(
        &self, local: &Path, dest: &Path, size: u64, modified: i64, replace: bool,
        mut progress: impl FnMut(u64) -> Result<()> + Send,
    ) -> Result<()> {
        self.check(dest, true)?;
        let staging = self.stage_for(dest);
        let mut source = tokio::fs::OpenOptions::new().read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(local).await?;
        let metadata = source.metadata().await?;
        ensure!(metadata.is_file() && metadata.len() == size, msg::source_changed());
        let result = async {
            match &self.backend {
                Backend::Adb(serial) => {
                    let mut child = adb::writer(serial, &staging)?;
                    let mut stdin = child.stdin.take().context(msg::missing_input())?;
                    let mut buffer = vec![0; CHUNK];
                    let mut sent = 0;
                    loop {
                        let count = source.read(&mut buffer).await?;
                        if count == 0 { break; }
                        ensure!(count as u64 <= size - sent, msg::source_changed());
                        timeout(IO_WAIT, stdin.write_all(&buffer[..count])).await
                            .context(msg::write_timeout())??;
                        sent += count as u64;
                        progress(sent)?;
                    }
                    drop(stdin);
                    adb::finish(child).await?;
                    ensure!(sent == size && adb::metadata(serial, &staging).await?.size == size,
                        msg::upload_size());
                    if modified > 0 {
                        if let Err(err) = adb::set_modified(serial, &staging, modified).await {
                            eprintln!("Không giữ được ngày sửa đổi: {err:#}");
                        }
                    }
                }
                Backend::Mtp(_, storage) => {
                    mtp::upload(storage, &staging, source, size, modified, &mut progress).await?;
                }
            }
            progress(size)?;
            self.rename(&staging, dest, replace).await
        }.await;
        if result.is_err() {
            let _ = self.remove(&staging, false, false).await;
        }
        result
    }

    pub async fn download(
        &self, remote: &Path, file: &mut File, size: u64, mut progress: impl FnMut(u64) -> Result<()> + Send,
    ) -> Result<()> {
        let mut source = self.open_reader(remote, 0, DownloadPacing::default()).await?;
        let mut read = 0;
        loop {
            let chunk = source.read(CHUNK).await?;
            if chunk.is_empty() { break; }
            ensure!(chunk.len() as u64 <= size - read, msg::source_changed());
            file.write_all(&chunk).await?;
            read += chunk.len() as u64;
            progress(read)?;
        }
        file.flush().await?;
        ensure!(read == size, msg::download_size(read, size));
        Ok(())
    }
}

pub enum Reader {
    Adb(Option<Child>),
    Mtp(Option<Box<FileDownload>>, Bytes),
}

impl Drop for Reader {
    fn drop(&mut self) {
        // A seek, closed preview or cancelled transfer can leave a partial
        // MTP transaction. Let the backend drain it off the UI thread.
        if let Self::Mtp(stream, _) = self {
            if let Some(mut download) = stream.take().filter(|d| d.holds_session()) {
                if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                    runtime.spawn(async move {
                        let _ = download.cancel(mtp_rs::DEFAULT_CANCEL_TIMEOUT).await;
                    });
                }
            }
        }
    }
}

impl Reader {
    pub async fn read(&mut self, count: usize) -> Result<Bytes> {
        if count == 0 { return Ok(Bytes::new()); }
        timeout(IO_WAIT, async {
            match self {
                Self::Adb(child) => {
                    let Some(proc) = child.as_mut() else { return Ok(Bytes::new()) };
                    let stdout = proc.stdout.as_mut().context(msg::missing_output())?;
                    let mut buffer = vec![0; count.min(CHUNK)];
                    let len = stdout.read(&mut buffer).await?;
                    if len == 0 {
                        adb::finish(child.take().context(msg::adb_ended())?).await?;
                    }
                    buffer.truncate(len);
                    Ok(Bytes::from(buffer))
                }
                Self::Mtp(download, buffer) => {
                    let Some(download) = download else { return Ok(Bytes::new()) };
                    if buffer.is_empty() {
                        match download.next_chunk().await {
                            Some(Ok(bytes)) => *buffer = bytes,
                            Some(Err(err)) => bail!(err),
                            None => return Ok(Bytes::new()),
                        }
                    }
                    Ok(buffer.split_to(count.min(buffer.len())))
                }
            }
        }).await.context(msg::read_timeout())?
    }
}
