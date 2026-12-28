use super::{adb_sandbox, virtual_disk};
use crate::{
    preview::{self, Content, Kind, Resource, Source, TEXT_LIMIT},
    remote::Remote,
};
use anyhow::{ensure, Context, Result};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

async fn upload(disk: &Remote, name: &str, bytes: &[u8]) -> Result<PathBuf> {
    let local = tempfile::NamedTempFile::new()?;
    std::fs::write(local.path(), bytes)?;
    let path = disk.root.join(name);
    disk.upload(
        local.path(),
        &path,
        bytes.len() as u64,
        0,
        false,
        |_| Ok(()),
    )
    .await?;
    Ok(path)
}

async fn request(url: &str, method: &str, headers: &str) -> Result<(String, Vec<u8>)> {
    let (host, resource) = url
        .strip_prefix("http://")
        .context("loopback URL")?
        .split_once('/')
        .context("missing route")?;
    ensure!(host.starts_with("127.0.0.1:"));
    let mut stream = TcpStream::connect(host).await?;
    let message = format!(
        "{method} /{resource} HTTP/1.1\r\nHost: {host}\r\n{headers}Connection: close\r\n\r\n"
    );
    stream.write_all(message.as_bytes()).await?;
    let mut data = Vec::new();
    timeout(
        Duration::from_secs(10),
        stream.take(2_000_000).read_to_end(&mut data),
    )
    .await??;
    let split = data
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .context("HTTP headers")?;
    let body = data.split_off(split + 4);
    Ok((String::from_utf8(data)?.to_lowercase(), body))
}

async fn previews(disk: &Remote) -> Result<()> {
    let source = || Source::Android(disk.clone());
    let progress = AtomicU64::default();
    let stop = CancellationToken::new();
    let _cleanup = stop.clone().drop_guard();

    let notes = "Hồ sơ.\r\n".repeat(50_000);
    let path = upload(disk, "Bài thử.txt", notes.as_bytes()).await?;
    let loaded = preview::prepare(source(), &path, &progress, stop.clone()).await?;
    let Content::Text(text) = loaded.content else {
        anyhow::bail!("missing text")
    };
    assert!(text.truncated);
    assert_eq!(text.row(0), "Hồ sơ.");
    assert!(text.text.len() <= TEXT_LIMIT);
    assert_eq!(progress.load(Ordering::Relaxed), 0);

    let image = include_bytes!("../../assets/AppIcon.png");
    let path = upload(disk, "ảnh 'mẫu'.PNG", image).await?;
    let loaded = preview::prepare(source(), &path, &progress, stop.clone()).await?;
    assert_eq!(loaded.kind, Kind::Image);
    let Content::Native(Resource::Cached(cache)) = &loaded.content else {
        anyhow::bail!("missing image")
    };
    assert_eq!(std::fs::read(cache)?, image.as_slice());
    assert_eq!(progress.load(Ordering::Relaxed), image.len() as u64);
    let copy = cache.to_path_buf();
    drop(loaded);
    assert!(!copy.exists());
    assert_eq!(disk.metadata(&path).await?.size, image.len() as u64);

    // The player first probes the start and end of a movie, then seeks back.
    let bytes: Vec<_> = (0..1_200_005).map(|i| (i % 251) as u8).collect();
    let path = upload(disk, "Clip có dấu.MP4", &bytes).await?;
    progress.store(0, Ordering::Relaxed);
    let loaded = preview::prepare(source(), &path, &progress, stop.clone()).await?;
    let Content::Native(Resource::Stream(url)) = loaded.content else {
        anyhow::bail!("media URL")
    };
    assert!(url.ends_with("/media.mp4"));
    assert_eq!(progress.load(Ordering::Relaxed), 0);

    let (headers, body) = request(&url, "HEAD", "").await?;
    assert!(headers.starts_with("http/1.1 200"), "{headers}");
    assert!(headers.contains("content-length: 1200005"));
    assert!(headers.contains("content-type: video/mp4"));
    assert!(body.is_empty());
    for (start, end) in [(0, 1), (1_200_000, 1_200_004), (4000, 750_001)] {
        let range = format!("Range: bytes={start}-{end}\r\n");
        let (headers, body) = request(&url, "GET", &range).await?;
        assert!(headers.starts_with("http/1.1 206"), "{headers}");
        assert!(headers.contains(&format!("content-range: bytes {start}-{end}/1200005")));
        ensure!(
            body == bytes[start..=end],
            "incorrect media bytes at {start}..={end}"
        );
    }
    let (headers, _) = request(&url, "GET", "Range: bytes=1200005-\r\n").await?;
    assert!(headers.starts_with("http/1.1 416"), "{headers}");
    let (headers, _) = request(&url.replace("media.mp4", "another.mp4"), "GET", "").await?;
    assert!(headers.starts_with("http/1.1 404"), "{headers}");
    stop.cancel();
    let host = url.trim_start_matches("http://").split('/').next().unwrap();
    timeout(Duration::from_secs(2), async {
        while TcpStream::connect(host).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    assert_eq!(disk.metadata(&path).await?.size, bytes.len() as u64);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn mtp_preview_cache_and_media_ranges() -> Result<()> {
    let root = tempfile::tempdir()?;
    let disk = virtual_disk(root.path()).await?;
    previews(&disk).await
}

#[tokio::test]
async fn oversized_remote_documents_skip_the_cache() -> Result<()> {
    let root = tempfile::tempdir()?;
    let sparse = std::fs::File::create(root.path().join("large.pdf"))?;
    sparse.set_len(preview::CACHE_LIMIT + 1)?;
    let disk = virtual_disk(root.path()).await?;
    let path = disk.root.join("large.pdf");
    let progress = AtomicU64::default();
    let loaded = preview::prepare(
        Source::Android(disk),
        &path,
        &progress,
        CancellationToken::new(),
    )
    .await?;
    assert!(matches!(loaded.content, Content::TooLarge));
    assert_eq!(progress.load(Ordering::Relaxed), 0);
    Ok(())
}

#[tokio::test]
async fn changed_length_never_writes_past_the_expected_size() -> Result<()> {
    let root = tempfile::tempdir()?;
    let disk = virtual_disk(root.path()).await?;
    let path = upload(&disk, "changed.bin", &[1; 8192]).await?;
    let local = tempfile::NamedTempFile::new()?;
    for expected in [10, 9000] {
        let mut file = tokio::fs::File::create(local.path()).await?;
        let result = disk.download(&path, &mut file, expected, |_| Ok(())).await;
        assert!(result.is_err());
        assert!(file.metadata().await?.len() <= expected);
    }
    assert_eq!(disk.metadata(&path).await?.size, 8192);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires an explicitly chosen Android device"]
async fn adb_preview_cache_and_media_ranges() -> Result<()> {
    let (parent, disk) = adb_sandbox().await?;
    let result = previews(&disk).await;
    parent.remove(&disk.root, true, true).await?;
    result
}
