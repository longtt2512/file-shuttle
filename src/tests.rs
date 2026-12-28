mod previews;

use crate::{adb, finder::Mount, remote::Remote};
use anyhow::{ensure, Context, Result};
use mtp_rs::{virtual_device::{VirtualDeviceConfig, VirtualStorageConfig}, MtpDevice};
use std::path::Path;
use uuid::Uuid;

pub(super) async fn virtual_disk(path: &Path) -> Result<Remote> {
    let device = MtpDevice::builder().open_virtual(VirtualDeviceConfig {
        storages: vec![VirtualStorageConfig {
            description: "Test Storage".into(), capacity: 64 * 1024 * 1024, backing_dir: path.into(),
            read_only: false,
        }],
        ..Default::default()
    }).await?;
    Ok(Remote::mtp(device.clone(), device.storages().await?.remove(0)))
}

async fn adb_sandbox() -> Result<(Remote, Remote)> {
    let serial = std::env::var("FILE_SHUTTLE_TEST_SERIAL").context("Chọn thiết bị thử bằng FILE_SHUTTLE_TEST_SERIAL")?;
    let root = Path::new("/storage/emulated/0");
    let size = adb::capacity(&serial, root).await?;
    let parent = Remote::adb(&serial, root.into(), size);
    let dir = root.join("Download").join(format!("ShuttleTest-{}", Uuid::new_v4()));
    parent.mkdir(&dir).await?;
    let sandbox = Remote::adb(&serial, dir, size);
    Ok((parent, sandbox))
}

async fn round_trip(disk: &Remote) -> Result<()> {
    let local = tempfile::tempdir()?;
    let sample: Vec<_> = (0..2_100_643u32).map(|i| (i % 251) as u8).collect();
    let src = local.path().join("test.bin");
    std::fs::write(&src, &sample)?;
    let dir = disk.root.join("Bộ  ảnh & video");
    disk.mkdir(&dir).await?;
    let path = dir.join("O'Brien  thứ $1 (trắng).bin");
    let size = sample.len() as u64;
    let mut sent = 0;
    disk.upload(&src, &path, size, 1700000000, false, |n| { sent = n; Ok(()) }).await?;
    ensure!(sent == size);
    let listing = disk.list(&dir).await?;
    ensure!(listing.len() == 1 && listing[0].size == size);
    if disk.id().starts_with("/storage/") { ensure!(listing[0].modified == 1700000000, "Ngày gửi sai: {}", listing[0].modified); }
    ensure!(listing[0].name == path.file_name().unwrap().to_str().unwrap());
    ensure!(disk.upload(&src, &path, size, 0, false, |_| Ok(())).await.is_err());
    let mut output = tokio::fs::File::create(local.path().join("result")) .await?;
    disk.download(&path, &mut output, size, |_| Ok(())).await?;
    ensure!(std::fs::read(local.path().join("result"))? == sample);
    let mut reader = disk.reader(&path, 999).await?;
    ensure!(reader.read(16).await?[..] == sample[999..1015]);
    drop(reader);
    let renamed = dir.join("renamed.bin");
    disk.rename(&path, &renamed, false).await?;
    ensure!(disk.remove(&disk.root, true, true).await.is_err());
    ensure!(disk.list(&disk.root.join("../")).await.is_err());
    std::fs::write(&src, b"")?;
    disk.upload(&src, &renamed, 0, 0, true, |_| Ok(())).await?;
    ensure!(disk.metadata(&renamed).await?.size == 0);
    disk.remove(&renamed, false, false).await?;
    ensure!(disk.list(&dir).await?.is_empty());
    disk.remove(&dir, true, false).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn mtp_round_trip() -> Result<()> {
    let root = tempfile::tempdir()?;
    let disk = virtual_disk(root.path()).await?;
    round_trip(&disk).await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires an explicitly chosen Android device"]
async fn adb_round_trip() -> Result<()> {
    let (parent, disk) = adb_sandbox().await?;
    let result = round_trip(&disk).await;
    parent.remove(&disk.root, true, true).await?;
    result
}

async fn mounted_round_trip(disk: Remote) -> Result<()> {
    let mount = Mount::start("Shuttle Test", disk.clone()).await?;
    let base = mount.path.clone();
    let result = tokio::task::spawn_blocking(move || -> Result<()> {
        let dir = base.join("Thư mục kiểm thử");
        std::fs::create_dir(&dir).context("Tạo thư mục qua Finder")?;
        let file = dir.join("Test File.txt");
        std::fs::write(&file, b"hello").context("Ghi tệp qua Finder")?;
        ensure!(std::fs::read(&file)? == b"hello");
        std::fs::write(&file, "Việt Nam").context("Ghi đè qua Finder")?;
        std::fs::rename(&file, dir.join("new.txt")).context("Đổi tên qua Finder")?;
        let name = dir.join("Bản nháp 123.bin");
        let bytes: Vec<_> = (0..4_195_843u32).map(|n| (n%247) as u8).collect();
        std::fs::write(&name, &bytes)?;
        ensure!(std::fs::read(&name)? == bytes);
        std::fs::remove_file(name)?;
        for layout in [".DS_Store","._.DS_Store"] {
            let layout = base.join(layout);
            std::fs::write(&layout, "test")?;
            ensure!(std::fs::read_to_string(&layout)? == "test");
        }
        Ok(())
    }).await?;
    let check = async {
        result?;
        let dir = disk.root.join("Thư mục kiểm thử");
        let file = dir.join("new.txt");
        let mut reader = disk.reader(&file, 0).await?;
        ensure!(reader.read(100).await?[..] == *"Việt Nam".as_bytes(), "Bản lưu trên thiết bị không khớp");
        drop(reader);
        let base = mount.path.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let dir = base.join("Thư mục kiểm thử");
            std::fs::remove_file(dir.join("new.txt"))?;
            std::fs::remove_dir(dir)?;
            Ok(())
        }).await??;
        ensure!(disk.list(&disk.root).await?.is_empty());
        Ok(())
    }.await;
    mount.unmount().await?;
    ensure!(!mount.active());
    check
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "mounts a temporary macOS volume"]
async fn finder_mtp() -> Result<()> {
    let root = tempfile::tempdir()?;
    mounted_round_trip(virtual_disk(root.path()).await?).await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires macOS and an explicitly chosen Android device"]
async fn finder_adb() -> Result<()> {
    let (parent, disk) = adb_sandbox().await?;
    let result = mounted_round_trip(disk.clone()).await;
    parent.remove(&disk.root, true, true).await?;
    result
}

async fn batch_round_trip(disk: &Remote) -> Result<()> {
    use crate::transfer::{Batch, Edit, Side};
    use tokio_util::sync::CancellationToken;

    let local = tempfile::tempdir()?;
    let source = local.path().join("Ảnh & video");
    std::fs::create_dir_all(source.join("Bộ sưu tập"))?;
    let bytes = vec![0x43; 731_187];
    std::fs::write(source.join("Bộ sưu tập/ảnh 01.jpg"), &bytes)?;
    std::fs::write(source.join("Trống.txt"), [])?;
    std::fs::write(source.join(".DS_Store"), "Không gửi")?;
    let folder = disk.root.join("Ảnh & video");
    let upload = || Batch {
        source: Side::Mac, remote: disk.clone(), paths: vec![source.clone()], dest: disk.root.clone(),
    };
    let mut last = 0;
    upload().run(CancellationToken::new(), |p| {
        assert_eq!(p.total, bytes.len() as u64);
        assert_eq!(p.count, 4);
        assert!((last..=p.total).contains(&p.bytes));
        last = p.bytes;
    }).await?;
    ensure!(last == bytes.len() as u64);
    ensure!(disk.list(&folder).await?.len() == 2);
    let duplicate = upload().run(CancellationToken::new(), |_| {}).await?;
    ensure!(duplicate.contains(&crate::i18n::kept_both(1)));
    ensure!(disk.list(&disk.root).await?.len() == 2);

    let download = || Batch {
        source: Side::Android, remote: disk.clone(), paths: vec![folder.clone()], dest: local.path().into(),
    };
    download().run(CancellationToken::new(), |_| {}).await?;
    let target = local.path().join("Ảnh & video 2");
    ensure!(std::fs::read(target.join("Bộ sưu tập/ảnh 01.jpg"))? == bytes);
    ensure!(std::fs::metadata(target.join("Trống.txt"))?.len() == 0);

    for batch in [upload(), download()] {
        let token = CancellationToken::new();
        let result = batch.run(token.clone(), |p| {
            if p.index == 1 { token.cancel(); }
        }).await;
        ensure!(result.is_err() && token.is_cancelled());
    }
    ensure!(std::fs::read_dir(local.path())?.count() == 2);
    ensure!(disk.list(&disk.root).await?.len() == 2);
    let mut started = false;
    let cancelled = disk.upload(&source.join("Bộ sưu tập/ảnh 01.jpg"), &folder.join("Trống.txt"),
        bytes.len() as u64, 0, true, |n| {
            started |= n > 0;
            ensure!(!started, "Hủy khi đang ghi");
            Ok(())
        }).await;
    ensure!(started && cancelled.is_err());
    ensure!(disk.metadata(&folder.join("Trống.txt")).await?.size == 0);
    ensure!(disk.list(&folder).await?.len() == 2);

    let created = disk.root.join("Tạm");
    let renamed = disk.root.join("Đã đổi");
    for edit in [
        Edit::NewFolder(created.clone()),
        Edit::Rename(created, renamed.clone()),
        Edit::Remove(vec![(renamed, true), (folder, true), (disk.root.join("Ảnh & video 2"), true)]),
    ] {
        edit.run(Side::Android, Some(disk.clone())).await?;
    }
    ensure!(disk.list(&disk.root).await?.is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn mtp_recursive_batch_and_cancellation() -> Result<()> {
    let root = tempfile::tempdir()?;
    batch_round_trip(&virtual_disk(root.path()).await?).await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires an explicitly chosen Android device"]
async fn adb_recursive_batch_and_cancellation() -> Result<()> {
    let (parent, disk) = adb_sandbox().await?;
    let result = batch_round_trip(&disk).await;
    parent.remove(&disk.root, true, true).await?;
    result
}
