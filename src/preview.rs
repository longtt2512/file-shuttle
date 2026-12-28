mod native;
pub use native::NativeView;

#[cfg(test)]
mod tests;

use crate::{
    finder,
    fs::{self, Entry},
    i18n as msg,
    remote::Remote,
};
use anyhow::{ensure, Context, Result};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tempfile::TempPath;
use tokio::{fs::File, io::AsyncReadExt, time::timeout};
use tokio_util::sync::CancellationToken;

// Limit both the amount transferred for a text preview and the layout work.
// Audio and video use range requests, so the cache limit never applies to them.
pub const TEXT_LIMIT: usize = 256 * 1024;
pub const CACHE_LIMIT: u64 = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Video,
    Audio,
    Pdf,
    Document,
    Text,
    Unknown,
}

impl Kind {
    pub fn from_path(path: &Path) -> Self {
        let extension = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        Self::from_extension(&extension.to_ascii_lowercase())
    }

    pub fn from_extension(extension: &str) -> Self {
        match extension {
            "jpg" | "jpeg" | "jpe" | "png" | "gif" | "webp" | "heic" | "heif" | "avif" | "bmp"
            | "tiff" | "tif" | "ico" | "icns" | "dng" | "cr2" | "nef" | "arw" => Self::Image,
            "mp4" | "mov" | "m4v" | "3gp" | "3gpp" | "3g2" | "mpg" | "mpeg" | "avi" | "mkv"
            | "webm" => Self::Video,
            "m4a" | "m4b" | "mp3" | "wav" | "flac" | "aac" | "aif" | "aiff" | "caf" | "alac"
            | "ogg" | "opus" => Self::Audio,
            "pdf" => Self::Pdf,
            "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx" | "pages" | "key" | "numbers"
            | "rtf" | "odt" | "ods" | "odp" => Self::Document,
            "" | "txt" | "text" | "md" | "markdown" | "log" | "csv" | "tsv" | "json" | "jsonl"
            | "xml" | "toml" | "yaml" | "yml" | "ini" | "conf" | "cfg" | "env" | "properties"
            | "html" | "htm" | "css" | "scss" | "svg" | "js" | "jsx" | "ts" | "tsx" | "py"
            | "rs" | "c" | "cc" | "cpp" | "h" | "hpp" | "m" | "swift" | "java" | "kt" | "kts"
            | "go" | "dart" | "php" | "rb" | "sh" | "zsh" | "sql" | "srt" | "vtt" | "gradle"
            | "diff" | "patch" => Self::Text,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Image => msg::image(),
            Self::Video => "Video",
            Self::Audio => msg::audio(),
            Self::Pdf => "PDF",
            Self::Document => msg::document(),
            Self::Text => msg::text(),
            Self::Unknown => msg::generic_file(),
        }
    }

    pub fn media(self) -> bool {
        matches!(self, Self::Audio | Self::Video)
    }
}

pub enum Source {
    Mac,
    Android(Remote),
}

pub enum Resource {
    Local(PathBuf),
    Cached(TempPath),
    Stream(String),
}

pub enum Content {
    Native(Resource),
    Text(TextSample),
    Empty,
    TooLarge,
    Unsupported,
}

pub struct Loaded {
    pub entry: Entry,
    pub kind: Kind,
    pub content: Content,
}

impl Source {
    async fn load(
        &self,
        path: &Path,
        progress: &AtomicU64,
        stop: CancellationToken,
    ) -> Result<Loaded> {
        let entry = match self {
            Self::Mac => {
                let path = path.to_owned();
                tokio::task::spawn_blocking(move || fs::local_entry(&path)).await??
            }
            Self::Android(remote) => remote.metadata(path).await?,
        };
        ensure!(!entry.is_dir && !entry.is_link, msg::preview_file_only());
        let mut kind = Kind::from_path(path);
        let content = if entry.size == 0 {
            Content::Empty
        } else if matches!(kind, Kind::Text | Kind::Unknown) {
            // Small files with unrecognized extensions can still be plain text.
            if kind == Kind::Unknown && entry.size > TEXT_LIMIT as u64 {
                Content::Unsupported
            } else {
                let bytes = self.prefix(path, entry.size).await?;
                match TextSample::decode(&bytes, entry.size > bytes.len() as u64) {
                    Some(sample) => {
                        kind = Kind::Text;
                        Content::Text(sample)
                    }
                    None => Content::Unsupported,
                }
            }
        } else {
            match self {
                Self::Mac => file_content(Resource::Local(path.to_owned()), kind).await?,
                Self::Android(remote) if kind.media() => {
                    let url =
                        finder::media_url(remote.clone(), path.to_owned(), entry.clone(), stop)
                            .await?;
                    Content::Native(Resource::Stream(url))
                }
                Self::Android(_) if entry.size > CACHE_LIMIT => Content::TooLarge,
                Self::Android(remote) => {
                    let cache = cache_file(remote, path, entry.size, progress).await?;
                    file_content(Resource::Cached(cache), kind).await?
                }
            }
        };
        Ok(Loaded {
            entry,
            kind,
            content,
        })
    }

    async fn prefix(&self, path: &Path, size: u64) -> Result<Vec<u8>> {
        let count = size.min(TEXT_LIMIT as u64) as usize;
        let mut bytes = Vec::with_capacity(count);
        match self {
            Self::Mac => {
                let file = tokio::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                    .open(path)
                    .await?;
                ensure!(file.metadata().await?.is_file(), msg::preview_file_only());
                file.take(count as u64).read_to_end(&mut bytes).await?;
            }
            Self::Android(remote) => {
                let mut source = remote.reader(path, 0).await?;
                while bytes.len() < count {
                    let chunk = source.read(count - bytes.len()).await?;
                    if chunk.is_empty() {
                        break;
                    }
                    bytes.extend_from_slice(&chunk);
                }
            }
        }
        ensure!(bytes.len() == count, msg::source_changed());
        Ok(bytes)
    }
}

async fn file_content(resource: Resource, kind: Kind) -> Result<Content> {
    if matches!(kind, Kind::Image | Kind::Pdf) {
        // Quick Look silently falls back to a generic icon for unreadable
        // images and PDFs. Check the container before presenting the view.
        let path = resource.file_path()?.to_owned();
        tokio::task::spawn_blocking(move || native::check_document(&path, kind)).await??;
    }
    Ok(Content::Native(resource))
}

async fn cache_file(
    remote: &Remote,
    path: &Path,
    size: u64,
    progress: &AtomicU64,
) -> Result<TempPath> {
    // Keep only the known extension. Drop the file immediately on failure,
    // cancellation or when its last preview view closes.
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .context(msg::invalid_name())?;
    let (file, temp) = tempfile::Builder::new()
        .prefix("FileShuttle-")
        .suffix(&format!(".{extension}"))
        .tempfile()?
        .into_parts();
    let mut output = File::from_std(file);
    remote
        .download(path, &mut output, size, |read| {
            progress.store(read, Ordering::Relaxed);
            Ok(())
        })
        .await?;
    drop(output);
    Ok(temp)
}

pub async fn prepare(
    source: Source,
    path: &Path,
    progress: &AtomicU64,
    stop: CancellationToken,
) -> Result<Loaded> {
    timeout(Duration::from_secs(120), source.load(path, progress, stop))
        .await
        .context(msg::preview_timeout())?
}

pub struct TextSample {
    pub text: String,
    pub truncated: bool,
    rows: Vec<std::ops::Range<usize>>,
}

impl TextSample {
    fn decode(bytes: &[u8], truncated: bool) -> Option<Self> {
        let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
            if !truncated && bytes.len() % 2 != 0 {
                return None;
            }
            let little_endian = bytes[0] == 0xff;
            let mut units: Vec<_> = bytes[2..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| {
                    if little_endian {
                        u16::from_le_bytes(pair)
                    } else {
                        u16::from_be_bytes(pair)
                    }
                })
                .collect();
            if truncated && matches!(units.last(), Some(0xd800..=0xdbff)) {
                units.pop();
            }
            String::from_utf16(&units).ok()?
        } else {
            let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
            let valid = match std::str::from_utf8(bytes) {
                Ok(text) => text,
                Err(err) if truncated && err.error_len().is_none() => {
                    std::str::from_utf8(&bytes[..err.valid_up_to()]).ok()?
                }
                Err(_) => return None,
            };
            valid.to_owned()
        };
        if text.chars().any(|c| c.is_control() && !c.is_whitespace()) {
            return None;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut rows = Vec::new();
        let mut start = 0;
        // Bound the work per visible row even for minified JSON or a very long log line.
        for line in text.split('\n') {
            let end = start + line.len();
            while end - start > 2048 {
                let split = text.floor_char_boundary(start + 2048);
                rows.push(start..split);
                start = split;
            }
            rows.push(start..end);
            start = end + 1;
        }
        Some(Self {
            text,
            truncated,
            rows,
        })
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn row(&self, i: usize) -> &str {
        &self.text[self.rows[i].clone()]
    }
}
