use crate::i18n as msg;
use crate::{device::{Device, Link, State}, fs::{self, Entry}, remote::Remote};
use anyhow::{bail, ensure, Context, Result};
use mtp_rs::{ByteRange, DownloadPacing, FileDownload, MtpDevice, NewObjectInfo, ObjectHandle, ObjectInfo, Storage, UtcOffset};
use std::{ops::ControlFlow, path::Path, time::Duration};
use tokio::{fs::File, time::timeout};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

pub async fn devices() -> Result<Vec<Device>> {
    let list = tokio::task::spawn_blocking(MtpDevice::list_devices).await??;
    Ok(list.into_iter().map(|d| {
        let serial = d.serial_number.filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{:04x}-{:04x}-{:x}", d.vendor_id, d.product_id, d.location_id));
        Device {
            serial, model: d.product.or(d.manufacturer).unwrap_or_else(|| msg::mtp_device().into()),
            state: State::Ready, link: Link::Mtp, mtp_location: Some(d.location_id),
        }
    }).collect())
}

pub async fn connect(location: u64) -> Result<(String, Vec<Remote>)> {
    let device = timeout(Duration::from_secs(12), MtpDevice::open_by_location(location)).await
        .context(msg::mtp_timeout())?
        .map_err(|err| {
            if err.is_exclusive_access() {
                anyhow::anyhow!(msg::mtp_busy())
            } else { err.into() }
        })?;
    let model = device.device_info().model.clone();
    let disks = device.storages().await?.into_iter().map(|storage| Remote::mtp(device.clone(), storage)).collect::<Vec<_>>();
    ensure!(!disks.is_empty(), msg::mtp_unlock());
    Ok((model, disks))
}

fn entry(info: ObjectInfo) -> Result<Entry> {
    fs::validate_component(&info.filename)?;
    let offset = UtcOffset::from_minutes((chrono::Local::now().offset().local_minus_utc() / 60) as i16)
        .unwrap_or(UtcOffset::UTC);
    Ok(Entry {
        is_dir: info.is_folder(), name: info.filename, size: info.size, is_link: false,
        modified: info.modified.and_then(|date| date.to_unix_seconds_with_fallback(offset)).unwrap_or(0),
    })
}

async fn find(storage: &Storage, path: &Path) -> Result<Option<ObjectInfo>> {
    let mut current = None;
    for segment in path.strip_prefix("/")? {
        let name = segment.to_str().context(msg::mtp_invalid_name())?;
        let parent = current.as_ref().map(|obj: &ObjectInfo| obj.handle);
        let files = storage.list_objects(parent).await?;
        current = Some(files.into_iter().find(|obj| obj.filename == name)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, msg::mtp_missing()))?);
    }
    Ok(current)
}

async fn object(storage: &Storage, path: &Path) -> Result<ObjectInfo> {
    find(storage, path).await?.context(msg::cannot_change_root())
}

async fn folder(storage: &Storage, path: &Path) -> Result<Option<ObjectHandle>> {
    match find(storage, path).await? {
        Some(obj) if obj.is_folder() => Ok(Some(obj.handle)),
        Some(_) => bail!(msg::not_folder()),
        None => Ok(None),
    }
}

pub async fn list(storage: &Storage, path: &Path) -> Result<Vec<Entry>> {
    let parent = folder(storage, path).await?;
    storage.list_objects(parent).await?.into_iter().map(entry).collect()
}

pub async fn metadata(storage: &Storage, path: &Path) -> Result<Entry> {
    entry(object(storage, path).await?)
}

async fn parent_for_new(storage: &Storage, path: &Path) -> Result<Option<ObjectHandle>> {
    let name = fs::folded(fs::name(path)?);
    let parent = folder(storage, path.parent().context(msg::missing_parent())?).await?;
    ensure!(!storage.list_objects(parent).await?.iter().any(|o| fs::folded(&o.filename) == name),
        std::io::Error::new(std::io::ErrorKind::AlreadyExists, msg::exists()));
    Ok(parent)
}

pub async fn mkdir(storage: &Storage, path: &Path) -> Result<()> {
    let parent = parent_for_new(storage, path).await?;
    storage.create_folder(parent, fs::name(path)?).await?;
    Ok(())
}

pub async fn remove(storage: &Storage, path: &Path, dir: bool, recursive: bool) -> Result<()> {
    let item = object(storage, path).await?;
    ensure!(item.is_folder() == dir, msg::item_changed());
    if dir && !recursive {
        ensure!(storage.list_objects(Some(item.handle)).await?.is_empty(), msg::folder_not_empty());
    }
    storage.delete(item.handle).await?;
    Ok(())
}

pub async fn rename(storage: &Storage, from: &Path, to: &Path, replace: bool) -> Result<()> {
    let item = object(storage, from).await?;
    let to_name = fs::name(to)?;
    let dest_parent = folder(storage, to.parent().context(msg::missing_parent())?).await?;
    let dest = storage.list_objects(dest_parent).await?.into_iter()
        .find(|obj| fs::folded(&obj.filename) == fs::folded(to_name) && obj.handle != item.handle);
    let moved = from.parent() != to.parent();
    ensure!(!moved || item.filename == to_name, msg::mtp_rename());
    // MTP has no atomic replace. Keep the previous object until the new name is accepted.
    let mut backup = None;
    if let Some(old) = dest {
        ensure!(replace && !old.is_folder() && !item.is_folder(),
            std::io::Error::new(std::io::ErrorKind::AlreadyExists, msg::exists()));
        let old_name = format!("FS-{}.bak", Uuid::new_v4());
        storage.rename(old.handle, &old_name).await?;
        backup = Some((old.handle, old_name));
    }
    let result = if moved {
        storage.move_object(item.handle, dest_parent.unwrap_or(ObjectHandle::ROOT), None).await
    } else {
        storage.rename(item.handle, to_name).await
    };
    if let Some((handle, backup_name)) = backup {
        if result.is_err() {
            storage.rename(handle, to_name).await
                .with_context(|| msg::backup_left(backup_name))?;
        } else if let Err(e) = storage.delete(handle).await {
            eprintln!("Không dọn được bản sao {backup_name}: {e}");
        }
    }
    result?;
    Ok(())
}

pub async fn reader(storage: &Storage, path: &Path, offset: u64, pacing: DownloadPacing) -> Result<FileDownload> {
    let file = object(storage, path).await?;
    let range = if offset == 0 { ByteRange::Full } else { ByteRange::From(offset) };
    Ok(storage.download_with_pacing(file.handle, range, pacing).await?)
}

pub async fn upload(
    storage: &Storage, path: &Path, file: File, size: u64, modified: i64,
    mut progress: impl FnMut(u64) -> Result<()> + Send,
) -> Result<()> {
    let parent = parent_for_new(storage, path).await?;
    let mut info = NewObjectInfo::file(fs::name(path)?, size);
    if modified > 0 {
        info.modified = mtp_rs::DateTime::from_unix_seconds(modified, UtcOffset::UTC);
    }
    let data = ReaderStream::with_capacity(file, 256 * 1024);
    let result = storage.upload_with_progress(parent, info, data, |p| {
        if progress(p.bytes_transferred).is_ok() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) }
    }).await;
    let handle = result?;
    ensure!(storage.get_object_info(handle).await?.size == size, msg::mtp_size());
    Ok(())
}
