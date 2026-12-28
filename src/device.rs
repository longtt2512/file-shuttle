use crate::i18n as msg;
use crate::{adb, mtp, remote::Remote};
use anyhow::{ensure, Context, Result};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Usb,
    Wifi,
    Mtp,
}

impl Link {
    pub fn title(self) -> &'static str {
        match self { Self::Usb => "ADB", Self::Mtp => "MTP", Self::Wifi => "Wi-Fi" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State { Ready, Unauthorized, Offline }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub model: String,
    pub link: Link,
    pub state: State,
    pub mtp_location: Option<u64>,
}

impl Device {
    pub fn id(&self) -> String {
        format!("{}:{}", if self.link == Link::Wifi { "wifi" } else { "usb" }, self.serial)
    }

    pub fn emulator(&self) -> bool {
        self.link == Link::Usb && self.serial.starts_with("emulator-")
    }

    pub async fn inspect(&self) -> Result<Details> {
        ensure!(self.state == State::Ready, msg::device_not_ready());
        if self.link == Link::Mtp {
            let (model, disks) = mtp::connect(self.mtp_location.context(msg::mtp_port())?).await?;
            return Ok(Details { model, version: String::new(), disks });
        }
        let (model, version, roots) = adb::properties(&self.serial).await?;
        let mut disks = Vec::new();
        for root in roots {
            let capacity = adb::capacity(&self.serial, &root).await.unwrap_or_default();
            disks.push(Remote::adb(&self.serial, root, capacity));
        }
        Ok(Details { model, version, disks })
    }
}

#[derive(Debug)]
pub struct Details {
    pub model: String,
    pub version: String,
    pub disks: Vec<Remote>,
}

#[derive(Default)]
pub struct Scan {
    pub devices: Vec<Device>,
    pub errors: Vec<String>,
    pub adb_failed: bool,
    pub mtp_failed: bool,
}

fn merge(usb: &mut Vec<Device>, mtp: Vec<Device>) {
    for item in mtp {
        if let Some(adb) = usb.iter_mut().find(|d| d.serial == item.serial && d.link == Link::Usb) {
            adb.mtp_location = item.mtp_location;
            if adb.state != State::Ready {
                *adb = item;
            }
        } else {
            usb.push(item);
        }
    }
}

pub async fn scan() -> Scan {
    let (adb, mtp) = tokio::join!(adb::devices(), tokio::time::timeout(Duration::from_secs(8), mtp::devices()));
    let mut scan = Scan::default();
    match adb {
        Ok(devices) => scan.devices = devices,
        Err(err) => { scan.adb_failed = true; scan.errors.push(format!("{err:#}")); }
    }
    match mtp {
        Ok(Ok(devices)) => merge(&mut scan.devices, devices),
        Ok(Err(err)) => { scan.mtp_failed = true; scan.errors.push(format!("MTP: {err:#}")); }
        Err(_) => { scan.mtp_failed = true; scan.errors.push(msg::mtp_scan_timeout().into()); }
    }
    scan.devices.sort_by_key(Device::id);
    scan.devices.dedup_by_key(|device| device.id());
    scan
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_usb_transports_by_serial_only() {
        let a = Device { serial: "one".into(), model: "Phone".into(), state: State::Ready, link: Link::Usb, mtp_location: None };
        let mut devices = vec![a.clone()];
        merge(&mut devices, vec![
            Device { link: Link::Mtp, mtp_location: Some(7), ..a.clone() },
            Device { link: Link::Mtp, serial: "two".into(), mtp_location: Some(8), ..a }
        ]);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].link, Link::Usb);
        assert_eq!(devices[0].mtp_location, Some(7));
        assert_eq!(devices[1].link, Link::Mtp);
    }
}
