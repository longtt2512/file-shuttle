use crate::i18n as msg;
use crate::adb;
use anyhow::{ensure, Context, Result};
use std::net::{IpAddr, SocketAddr};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    pub address: SocketAddr,
    pub pairing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiAction {
    Connected(SocketAddr),
    Paired,
    Disconnected,
}

impl WifiAction {
    pub fn message(self) -> String {
        match self {
            Self::Connected(address) => msg::wifi_connected(address),
            Self::Paired => msg::paired().into(),
            Self::Disconnected => msg::wifi_disconnected().into(),
        }
    }
}

pub struct QrSession {
    pub name: String,
    pub password: String,
}

impl QrSession {
    pub fn new() -> Self {
        Self {
            name: format!("studio-{}", &Uuid::new_v4().simple().to_string()[..12]),
            password: Uuid::new_v4().simple().to_string()[..16].into(),
        }
    }

    pub fn data(&self) -> String {
        format!("WIFI:T:ADB;S:{};P:{};;", self.name, self.password)
    }
}

pub fn address(input: &str, pairing: bool) -> Result<SocketAddr> {
    let input = input.trim();
    let addr = if let Ok(ip) = input.parse::<IpAddr>() {
        ensure!(!pairing, msg::missing_port());
        SocketAddr::new(ip, 5555)
    } else {
        input.parse().context(msg::enter_ip())?
    };
    ensure!(addr.port() != 0 && !addr.ip().is_unspecified() && !addr.ip().is_multicast(), msg::invalid_address());
    Ok(addr)
}

fn parse_services(out: &str) -> Vec<Service> {
    out.lines().filter_map(|line| {
        let mut pieces = line.split_whitespace();
        let name = pieces.next()?;
        let pairing = match pieces.next()?.trim_end_matches('.') {
            "_adb-tls-pairing._tcp" => true,
            "_adb-tls-connect._tcp" => false,
            _ => return None,
        };
        Some(Service { name: name.to_string(), address: pieces.next()?.parse().ok()?, pairing })
    }).collect()
}

pub async fn services() -> Result<Vec<Service>> {
    Ok(parse_services(&adb::run(&["mdns", "services"], None).await?))
}

pub async fn connect(address: SocketAddr) -> Result<WifiAction> {
    let endpoint = address.to_string();
    let output = adb::run(&["connect", &endpoint], None).await?;
    let response = output.trim();
    ensure!(response.starts_with("connected to ") || response.starts_with("already connected to "),
        msg::pair_error(response));
    Ok(WifiAction::Connected(address))
}

pub async fn pair(address: SocketAddr, code: &str) -> Result<WifiAction> {
    // Use stdin so the pairing code never becomes a process argument or a preference.
    let output = adb::run(&["pair", &address.to_string()], Some(code)).await?;
    ensure!(output.contains("Successfully paired"), msg::pair_failed());
    if let Ok(services) = services().await {
        if let Some(target) = services.iter().find(|s| !s.pairing && s.address.ip() == address.ip()) {
            if let Ok(msg) = connect(target.address).await { return Ok(msg); }
        }
    }
    Ok(WifiAction::Paired)
}

pub async fn disconnect(serial: &str) -> Result<WifiAction> {
    ensure!(!serial.trim().is_empty(), msg::no_wifi_device());
    let result = adb::run(&["disconnect", serial], None).await?;
    ensure!(result.contains("disconnected"), msg::disconnect_error(result.trim()));
    Ok(WifiAction::Disconnected)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_pairing_and_connection_ports() {
        assert_eq!(address("10.0.0.7", false).unwrap().port(), 5555);
        assert!(address("10.0.0.7", true).is_err());
        assert_eq!(address("[::1]:39522", true).unwrap().port(), 39522);
        assert!(address("10.0.0.7:0", true).is_err());
        let list = parse_services("List of discovered mdns services\nstudio-f123 _adb-tls-pairing._tcp. 10.0.0.7:33210\nadb-D1 _adb-tls-connect._tcp 10.0.0.7:38722\n");
        assert_eq!(list.len(), 2);
        assert!(list[0].pairing);
        assert!(!list[1].pairing);
    }
}
