mod disk;
mod file;
mod media;

pub use media::media_url;
use crate::{fs, i18n as msg, remote::Remote};
use anyhow::{bail, ensure, Context, Result};
use dav_server::{body::Body, memls::MemLs, DavConfig, DavHandler};
use disk::Disk;
use hyper::{server::conn::http1, service::service_fn, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use std::{
    convert::Infallible,
    os::unix::{ffi::OsStrExt, fs::DirBuilderExt},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{net::TcpListener, process::Command, task::JoinSet, time::timeout};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub struct Mount {
    pub path: PathBuf,
    disk: Disk,
    stop: CancellationToken,
}

impl Mount {
    pub async fn start(name: &str, remote: Remote) -> Result<Self> {
        let volume_name: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '/' | ':' | '\\'))
            .take(55).collect();
        let volume_name = volume_name.trim().trim_matches('.');
        let volume_name = if volume_name.is_empty() { "Android" } else { volume_name };
        let parent = fs::home().join("Library/Caches/com.fileshuttle.app/Volumes");
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&parent)?;
        let path = parent.canonicalize()?.join(Uuid::new_v4().simple().to_string());
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        let options = if remote.writable { "noexec,nosuid,nodev" } else { "rdonly,noexec,nosuid,nodev" };
        let disk = Disk::new(remote);
        let mount = Mount { path, disk, stop: CancellationToken::new() };
        let config = DavHandler::builder().filesystem(Box::new(mount.disk.clone())).locksystem(MemLs::new());
        let url = serve(config, "", mount.stop.clone()).await?;
        let out = timeout(Duration::from_secs(30), Command::new("/sbin/mount_webdav")
            // Suppress OS dialogs so mounts can finish while the desktop is locked.
            .args(["-S", "-o", options, "-v", volume_name, &url])
            .arg(&mount.path).kill_on_drop(true).output()).await
            .context(msg::finder_timeout())??;
        if !out.status.success() {
            let error = String::from_utf8_lossy(&out.stderr).replace(&url, "File Shuttle");
            bail!(msg::mount_error(out.status, error.trim()));
        }
        ensure!(mounted(&mount.path), msg::finder_unmounted());
        Ok(mount)
    }

    pub fn refresh(&self) {
        self.disk.invalidate();
    }

    pub fn active(&self) -> bool {
        mounted(&self.path)
    }

    pub async fn unmount(&self) -> Result<()> {
        if !self.active() { return Ok(()); }
        let out = timeout(Duration::from_secs(12), Command::new("/sbin/umount")
            .arg(&self.path).kill_on_drop(true).output()).await
            .context(msg::eject_timeout())??;
        ensure!(out.status.success() || !self.active(),
            msg::eject_error(String::from_utf8_lossy(&out.stderr).trim()));
        self.stop.cancel();
        Ok(())
    }
}

impl Drop for Mount {
    fn drop(&mut self) {
        // Never recursively remove a mountpoint. Even on shutdown it may still expose Android.
        if mounted(&self.path) {
            let _ = std::process::Command::new("/sbin/umount").arg(&self.path).output();
        }
        self.stop.cancel();
        let _ = std::fs::remove_dir(&self.path);
    }
}

/// Query the local mount table. A stat on a detached WebDAV volume can block
/// the UI until the kernel times out its connection to the Android device.
fn mounted(path: &Path) -> bool {
    let mut entries = Vec::<libc::statfs>::with_capacity(32);
    loop {
        let bytes = entries.capacity() * std::mem::size_of::<libc::statfs>();
        // SAFETY: getfsstat writes at most 'bytes' bytes to the allocated buffer.
        let count = unsafe { libc::getfsstat(entries.as_mut_ptr(), bytes as i32, libc::MNT_NOWAIT) };
        if count < 0 { return false; }
        let count = count as usize;
        if count < entries.capacity() {
            // SAFETY: the OS initialized exactly 'count' entries, within capacity.
            unsafe { entries.set_len(count); }
            return entries.iter().any(|entry| {
                let bytes = entry.f_mntonname.iter().take_while(|&&c| c != 0).map(|&c| c as u8);
                bytes.eq(path.as_os_str().as_bytes().iter().copied())
            });
        }
        entries.reserve(count + 16);
    }
}

/// Each Finder mount or media player has an independent loopback endpoint.
/// Dropping the connection set on cancellation also stops in-flight range reads.
async fn serve(config: DavConfig, resource: &str, stop: CancellationToken) -> Result<String> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let host = listener.local_addr()?.to_string();
    let prefix = format!("/{}", Uuid::new_v4().simple());
    let url = format!("http://{host}{prefix}/{resource}");
    let handler = config.strip_prefix(prefix).read_buf_size(256 * 1024)
        .autoindex(false).build_handler();
    tokio::spawn(async move {
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                _ = stop.cancelled() => break,
                Some(_) = connections.join_next(), if !connections.is_empty() => {}
                accepted = listener.accept(), if connections.len() < 32 => {
                    let Ok((stream, _)) = accepted else { break };
                    let handler = handler.clone();
                    let host = host.clone();
                    connections.spawn(async move {
                        let service = service_fn(move |req: Request<hyper::body::Incoming>| {
                            let valid_host = req.headers().get("host")
                                .is_some_and(|value| value.as_bytes() == host.as_bytes());
                            let handler = handler.clone();
                            async move {
                                let response = if !valid_host || req.headers().contains_key("origin") {
                                    let mut response = Response::new(Body::empty());
                                    *response.status_mut() = StatusCode::FORBIDDEN;
                                    response
                                } else {
                                    handler.handle(req).await
                                };
                                Ok::<_, Infallible>(response)
                            }
                        });
                        let _ = http1::Builder::new().serve_connection(TokioIo::new(stream), service).await;
                    });
                }
            }
        }
    });
    Ok(url)
}
