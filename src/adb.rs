use crate::i18n as msg;
use crate::{device::{Device, Link, State}, fs::{self, Entry}};
use anyhow::{anyhow, bail, ensure, Context, Result};
use chrono::{Local, NaiveDateTime, TimeZone};
use std::{
    path::{Path, PathBuf},
    process::{Output, Stdio},
    sync::OnceLock,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, process::{Child, Command}, time::timeout};

fn executable() -> &'static Path {
    static ADB: OnceLock<PathBuf> = OnceLock::new();
    ADB.get_or_init(|| {
        if let Some(path) = std::env::var_os("FILE_SHUTTLE_ADB") {
            return path.into();
        }
        let mut paths = vec![fs::home().join("Library/Android/sdk/platform-tools/adb")];
        for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
            if let Some(path) = std::env::var_os(var) {
                paths.push(PathBuf::from(path).join("platform-tools/adb"));
            }
        }
        paths.extend(["/opt/homebrew/bin/adb", "/usr/local/bin/adb", "/usr/bin/adb"].map(PathBuf::from));
        paths.into_iter().find(|p| p.is_file()).unwrap_or_else(|| "adb".into())
    })
}

fn command() -> Command {
    let mut cmd = Command::new(executable());
    cmd.kill_on_drop(true).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd
}

fn check(out: Output) -> Result<String> {
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let message = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
        if message.contains("No such file or directory") {
            return Err(std::io::Error::new(std::io::ErrorKind::NotFound, message.to_owned()).into());
        }
        if message.contains("File exists") {
            return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, msg::exists()).into());
        }
        bail!("ADB ({}): {}", out.status, message);
    }
    Ok(stdout.into_owned())
}

pub async fn run(args: &[&str], input: Option<&str>) -> Result<String> {
    let mut cmd = command();
    cmd.args(args);
    if input.is_some() { cmd.stdin(Stdio::piped()); }
    let mut child = cmd.spawn().context(msg::missing_adb())?;
    if let Some(input) = input {
        let mut stdin = child.stdin.take().context(msg::missing_input())?;
        stdin.write_all(format!("{input}\n").as_bytes()).await?;
        stdin.shutdown().await?;
    }
    let out = timeout(Duration::from_secs(18), child.wait_with_output()).await
        .context(msg::adb_timeout())??;
    check(out)
}

fn parse_devices(out: &str) -> Vec<Device> {
    out.lines().filter_map(|line| {
        let mut parts = line.split_whitespace();
        let serial = parts.next()?;
        let state = match parts.next()? {
            "device" => State::Ready,
            "unauthorized" | "authorizing" => State::Unauthorized,
            "offline" => State::Offline,
            _ => return None,
        };
        let mut model = String::new();
        let mut usb = false;
        for part in parts {
            if let Some(m) = part.strip_prefix("model:") { model = m.replace('_', " "); }
            usb |= part.starts_with("usb:");
        }
        let wifi = !usb && (serial.contains(':') || serial.contains("._adb-tls-connect."));
        Some(Device {
            serial: serial.into(), model: if model.is_empty() { "Android".into() } else { model },
            state, link: if wifi { Link::Wifi } else { Link::Usb }, mtp_location: None,
        })
    }).collect()
}

pub async fn devices() -> Result<Vec<Device>> {
    Ok(parse_devices(&run(&["devices", "-l"], None).await?))
}

// adb shell combines its arguments into one command. Quote every path on the Android side.
fn quote(path: &Path) -> Result<String> {
    let path = fs::text(path)?;
    ensure!(!path.contains('\0'), msg::null_path());
    Ok(format!("'{}'", path.replace('\'', "'\\''")))
}

pub async fn shell(serial: &str, script: &str) -> Result<String> {
    run(&["-s", serial, "shell", "-T", script], None).await
}

pub async fn properties(serial: &str) -> Result<(String, String, Vec<PathBuf>)> {
    let out = shell(serial, r#"getprop ro.product.marketname
getprop ro.vendor.oplus.market.name
getprop ro.product.odm.marketname
getprop ro.product.model
getprop ro.build.version.release
readlink -f /sdcard
for dir in /storage/????-????; do if [ -d "$dir" ]; then echo "$dir"; fi; done"#).await?;
    let mut lines = out.lines().map(str::trim);
    let names: Vec<_> = lines.by_ref().take(4).collect();
    let name = names.into_iter().find(|n| !n.is_empty()).unwrap_or("Android");
    let version = lines.next().unwrap_or_default();
    let primary = lines.next().filter(|p| p.strip_prefix("/storage/emulated/")
        .is_some_and(|uid| uid.parse::<u32>().is_ok())).unwrap_or("/storage/emulated/0");
    let mut roots = vec![PathBuf::from(primary)];
    roots.extend(lines.filter(|p| p.strip_prefix("/storage/").is_some_and(|id| {
        id.len() == 9 && id.as_bytes()[4] == b'-' && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
    })).map(PathBuf::from));
    let name = if serial.starts_with("emulator-") && name.starts_with("sdk_gphone") {
        "Android Emulator".into()
    } else { name.replace('_', " ") };
    Ok((name, version.into(), roots))
}

pub async fn capacity(serial: &str, root: &Path) -> Result<(u64, u64)> {
    let out = shell(serial, &format!("df -k {}", quote(root)?)).await?;
    let fields: Vec<_> = out.lines().last().unwrap_or("").split_whitespace().collect();
    ensure!(fields.len() >= 4, msg::capacity_error());
    Ok((fields[1].parse::<u64>()? * 1024, fields[3].parse::<u64>()? * 1024))
}

fn parse_find(out: &str) -> Result<Vec<Entry>> {
    out.split_terminator('\0').map(|line| {
        let mut fields = line.splitn(4, ' ');
        let mode = fields.next().context(msg::missing_type())?;
        let size = fields.next().context(msg::missing_size())?.parse()?;
        let modified = fields.next().and_then(|t| t.split('.').next())
            .context(msg::missing_date())?.parse()?;
        let name = fields.next().context(msg::missing_name())?;
        fs::validate_component(name)?;
        Ok(Entry {
            name: name.into(), is_dir: mode.starts_with('d'), size, modified,
            is_link: !mode.starts_with(['d', '-']),
        })
    }).collect()
}

// Older toybox builds don't support find -printf. Consume only the seven fixed
// fields of ls so repeated spaces in the filename are not collapsed.
fn parse_ls_line(line: &str) -> Option<Entry> {
    let mut rest = line;
    let mut fields = Vec::with_capacity(7);
    for _ in 0..7 {
        rest = rest.trim_start();
        let i = rest.find(char::is_whitespace)?;
        fields.push(&rest[..i]);
        rest = &rest[i + 1..];
    }
    let mode = fields[0];
    let name = if mode.starts_with('l') { rest.split_once(" -> ")?.0 } else { rest.trim_end_matches('/') };
    fs::validate_component(name).ok()?;
    let date = format!("{} {}", fields[5], fields[6]);
    let modified = NaiveDateTime::parse_from_str(&date, "%Y-%m-%d %H:%M").ok()
        .and_then(|when| Local.from_local_datetime(&when).earliest()).map_or(0, |dt| dt.timestamp());
    Some(Entry {
        name: name.into(), is_dir: mode.starts_with('d'), size: fields[4].parse().ok()?, modified,
        is_link: !mode.starts_with(['d', '-']),
    })
}

pub async fn list(serial: &str, dir: &Path) -> Result<Vec<Entry>> {
    let path = quote(dir)?;
    // No terminal formatting, no per-file shell processes. NUL also preserves line breaks.
    let script = format!(r#"cd {path} && find . -mindepth 1 -maxdepth 1 -printf '%M %s %T@ %P\0'"#);
    match shell(serial, &script).await {
        Ok(out) => parse_find(&out),
        Err(err) if err.to_string().contains("printf") => {
            let out = shell(serial, &format!("cd {path} && ls -lAp")).await?;
            out.lines().filter(|l| !l.starts_with("total ") && !l.is_empty())
                .map(|line| parse_ls_line(line).context(msg::bad_listing())).collect()
        }
        Err(err) => Err(err),
    }
}

pub async fn metadata(serial: &str, path: &Path) -> Result<Entry> {
    let out = shell(serial, &format!("stat -c '%f %s %Y' {}", quote(path)?)).await?;
    let mut fields = out.split_whitespace();
    let mode = u32::from_str_radix(fields.next().context(msg::missing_permissions())?, 16)? & 0xf000;
    Ok(Entry {
        name: fs::name(path)?.into(), is_dir: mode == 0x4000, is_link: !matches!(mode, 0x4000 | 0x8000),
        size: fields.next().context(msg::missing_size())?.parse()?,
        modified: fields.next().context(msg::missing_date())?.parse()?,
    })
}

pub async fn mkdir(serial: &str, path: &Path) -> Result<()> {
    shell(serial, &format!("mkdir {}", quote(path)?)).await?;
    Ok(())
}

pub async fn remove(serial: &str, path: &Path, dir: bool, recursive: bool) -> Result<()> {
    let op = match (dir, recursive) {
        (true, true) => "rm -r",
        (true, false) => "rmdir",
        _ => "rm",
    };
    shell(serial, &format!("{op} {}", quote(path)?)).await?;
    Ok(())
}

pub async fn rename(serial: &str, from: &Path, to: &Path, replace: bool) -> Result<()> {
    let from = quote(from)?;
    let to = quote(to)?;
    let script = if replace {
        format!("test ! -d {to} && mv -f {from} {to}")
    } else {
        // -n can exit successfully even if the move was skipped.
        format!("if [ -e {to} ] || [ -L {to} ]; then echo 'File exists' >&2; exit 1; fi\nmv -n {from} {to} && test ! -e {from}")
    };
    shell(serial, &script).await?;
    Ok(())
}

pub fn reader(serial: &str, path: &Path, offset: u64) -> Result<Child> {
    let path = quote(path)?;
    let script = if offset == 0 { format!("cat {path}") } else { format!("tail -c +{} {path}", offset + 1) };
    Ok(command().args(["-s", serial, "shell", "-T", &script]).spawn()?)
}

pub fn writer(serial: &str, path: &Path) -> Result<Child> {
    let path = quote(path)?;
    // Only write new files. The caller publishes the staging file by rename.
    let script = format!("set -C; cat > {path}");
    Ok(command().args(["-s", serial, "shell", "-T", &script]).stdin(Stdio::piped()).spawn()?)
}

pub async fn finish(child: Child) -> Result<()> {
    let out = timeout(Duration::from_secs(30), child.wait_with_output()).await
        .map_err(|_| anyhow!(msg::confirmation_timeout()))??;
    check(out)?;
    Ok(())
}

pub async fn set_modified(serial: &str, path: &Path, modified: i64) -> Result<()> {
    shell(serial, &format!("touch -c -d '@{modified}' {}", quote(path)?)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_transport_and_authorization() {
        let d = parse_devices("List of devices attached\nA device usb:2-2 model:OPPO_Pad transport_id:1\nB\tunauthorized\n10.0.0.2:3456 offline\nadb-abcd._adb-tls-connect._tcp device model:Pixel\n");
        assert_eq!(d.len(), 4);
        assert_eq!(d[0].model, "OPPO Pad");
        assert_eq!(d[1].state, State::Unauthorized);
        assert_eq!(d[2].link, Link::Wifi);
        assert_eq!(d[3].link, Link::Wifi);
    }

    #[test]
    fn ls_preserves_spaces_and_links() {
        let file = parse_ls_line("-rw-rw---- 1 u0_a304 media_rw 8038049 2026-12-27 20:19  bài  thi.pdf").unwrap();
        assert_eq!(file.name, " bài  thi.pdf");
        assert_eq!(file.size, 8038049);
        assert!(parse_ls_line("drwxrws--- 2 u0 users 3452 2025-12-31 23:00 Ảnh/").unwrap().is_dir);
        assert!(parse_ls_line("lrwxrwxrwx 1 root root 3 2025-12-31 23:00 abc -> xyz").unwrap().is_link);
        assert!(parse_ls_line("total 4").is_none());
    }

    #[test]
    fn nul_names_and_shell_quotes() {
        let files = parse_find("-rw-rw---- 42 1700000000.34 thư  mục\n'a'\0drwxrwxrwx 0 0.0 .ẩn\0").unwrap();
        assert_eq!(files[0].name, "thư  mục\n'a'");
        assert_eq!(files[1].name, ".ẩn");
        assert!(parse_find("-rw-rw---- 3 0.0 ../a\0").is_err());
        assert_eq!(quote(Path::new("/foo/O'Brien & $")).unwrap(), "'/foo/O'\\''Brien & $'");
    }
}
