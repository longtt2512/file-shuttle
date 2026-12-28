use super::disk::{map_error, Disk};
use crate::{fs::Entry, remote::Reader};
use bytes::{Buf, Bytes};
use dav_server::fs::{DavFile, DavMetaData, FsError, FsFuture, FsResult, OpenOptions};
use std::{fmt, io::SeekFrom, path::PathBuf};
use tempfile::TempPath;
use tokio::{fs::File, io::{AsyncSeekExt, AsyncWriteExt}, sync::Mutex};

struct WriteBuffer {
    path: TempPath,
    file: File,
    expected: Option<u64>,
    received: u64,
}

pub(super) struct Handle {
    disk: Disk,
    path: PathBuf,
    original: Option<Entry>,
    pos: u64,
    reader: Mutex<Option<Reader>>,
    output: Option<WriteBuffer>,
}

impl fmt::Debug for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handle").field("path", &self.path).finish()
    }
}

impl Handle {
    pub async fn open(disk: Disk, path: PathBuf, original: Option<Entry>, opts: OpenOptions) -> FsResult<Self> {
        let mut pos = 0;
        let output = if opts.write {
            // Unfinished requests only affect a private temp file. A successful PUT
            // commits once in flush, not when a connection is dropped.
            let (file, temp) = tempfile::NamedTempFile::new()?.into_parts();
            let mut file = File::from_std(file);
            if !opts.truncate {
                if let Some(item) = &original {
                    disk.remote.download(&path, &mut file, item.size, |_| Ok(())).await.map_err(map_error)?;
                    pos = if opts.append { item.size } else { 0 };
                    file.seek(SeekFrom::Start(pos)).await?;
                } else if opts.size.is_none() {
                    // A LOCK on a missing resource creates it without calling flush.
                    disk.commit(&temp, &path, 0, None).await?;
                }
            }
            Some(WriteBuffer { path: temp, file, expected: opts.size, received: 0 })
        } else { None };
        Ok(Self { disk, path, original, pos, reader: Mutex::new(None), output })
    }
}

impl DavFile for Handle {
    fn metadata(&mut self) -> FsFuture<'_, Box<dyn DavMetaData>> {
        Box::pin(async move {
            let mut entry = self.original.clone().unwrap_or_else(|| Entry {
                name: self.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                is_dir: false, is_link: false, size: 0, modified: 0,
            });
            if let Some(output) = &self.output { entry.size = output.file.metadata().await?.len(); }
            Ok(Box::new(entry) as Box<dyn DavMetaData>)
        })
    }

    fn write_buf(&mut self, mut buf: Box<dyn Buf + Send>) -> FsFuture<'_, ()> {
        self.write_bytes(buf.copy_to_bytes(buf.remaining()))
    }

    fn write_bytes(&mut self, buf: Bytes) -> FsFuture<'_, ()> {
        Box::pin(async move {
            let output = self.output.as_mut().ok_or(FsError::Forbidden)?;
            output.file.write_all(&buf).await?;
            self.pos += buf.len() as u64;
            output.received += buf.len() as u64;
            Ok(())
        })
    }

    fn read_bytes(&mut self, count: usize) -> FsFuture<'_, Bytes> {
        Box::pin(async move {
            let size = self.original.as_ref().ok_or(FsError::NotFound)?.size;
            if self.pos >= size || count == 0 { return Ok(Bytes::new()); }
            let reader = self.reader.get_mut();
            if reader.is_none() {
                *reader = Some(self.disk.remote.reader(&self.path, self.pos).await.map_err(map_error)?);
            }
            let chunk = reader.as_mut().ok_or(FsError::GeneralFailure)?
                .read(count.min((size - self.pos) as usize)).await.map_err(map_error)?;
            if chunk.is_empty() { return Err(FsError::GeneralFailure); }
            self.pos += chunk.len() as u64;
            Ok(chunk)
        })
    }

    fn seek(&mut self, pos: SeekFrom) -> FsFuture<'_, u64> {
        Box::pin(async move {
            let next = if let Some(out) = &mut self.output {
                out.file.seek(pos).await?
            } else {
                let len = self.original.as_ref().map_or(0, |e| e.size);
                match pos {
                    SeekFrom::Start(n) => Some(n),
                    SeekFrom::Current(n) => self.pos.checked_add_signed(n),
                    SeekFrom::End(n) => len.checked_add_signed(n),
                }.ok_or(FsError::GeneralFailure)?
            };
            if self.pos != next {
                *self.reader.get_mut() = None;
                self.pos = next;
            }
            Ok(next)
        })
    }

    fn flush(&mut self) -> FsFuture<'_, ()> {
        Box::pin(async move {
            let Some(mut out) = self.output.take() else { return Ok(()) };
            if out.expected.is_some_and(|expected| out.received != expected) { return Err(FsError::GeneralFailure); }
            out.file.flush().await?;
            let size = out.file.metadata().await?.len();
            self.disk.commit(&out.path, &self.path, size, self.original.as_ref()).await
        })
    }
}
