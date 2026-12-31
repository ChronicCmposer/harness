use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::Duration;

use mdns_sd::{ServiceDaemon, ServiceInfo, UnregisterStatus};

use crate::options::MdnsConfig;

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceRecord {
    pub service_type: String,
    pub instance_name: String,
    pub host_name: String,
    pub address: IpAddr,
    pub port: u16,
    pub txt: BTreeMap<String, String>,
}

impl ServiceRecord {
    pub fn from_config(config: &MdnsConfig, address: IpAddr, port: u16) -> Self {
        Self {
            service_type: config.service_type.clone(),
            instance_name: config.instance_name.clone(),
            host_name: config.host_name.clone(),
            address,
            port,
            txt: config.txt.clone(),
        }
    }
}

pub trait Advertisement: Send {
    fn unregister(&mut self) -> Result<(), String>;
}

pub trait Advertiser: Send + Sync {
    fn advertise(&self, record: &ServiceRecord) -> Result<Box<dyn Advertisement>, String>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MdnsAdvertiser;

fn service_info(record: &ServiceRecord) -> Result<ServiceInfo, String> {
    let properties: Vec<(&str, &str)> = record
        .txt
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    ServiceInfo::new(
        &record.service_type,
        &record.instance_name,
        &record.host_name,
        record.address,
        record.port,
        &properties[..],
    )
    .map_err(|error| format!("invalid mDNS service record: {error}"))
}

fn shutdown_daemon(daemon: ServiceDaemon) -> Result<(), String> {
    match daemon.shutdown() {
        Ok(receiver) => match receiver.recv_timeout(SHUTDOWN_TIMEOUT) {
            Ok(_) => Ok(()),
            Err(error) => Err(format!("mDNS shutdown did not finish: {error}")),
        },
        Err(error) => Err(format!("mDNS shutdown failed: {error}")),
    }
}

struct MdnsAdvertisement {
    daemon: Option<ServiceDaemon>,
    fullname: String,
}

impl MdnsAdvertisement {
    fn stop(&mut self) -> Result<(), String> {
        let Some(daemon) = self.daemon.take() else {
            return Ok(());
        };
        let unregister_result = match daemon.unregister(&self.fullname) {
            Ok(receiver) => match receiver.recv_timeout(SHUTDOWN_TIMEOUT) {
                Ok(UnregisterStatus::OK) => Ok(()),
                Ok(UnregisterStatus::NotFound) => Err(format!(
                    "mDNS service {} was not registered",
                    self.fullname
                )),
                Err(error) => Err(format!(
                    "mDNS unregister for {} did not finish: {error}",
                    self.fullname
                )),
            },
            Err(error) => Err(format!("mDNS unregister failed: {error}")),
        };
        let shutdown_result = shutdown_daemon(daemon);
        unregister_result.and(shutdown_result)
    }
}

impl Advertisement for MdnsAdvertisement {
    fn unregister(&mut self) -> Result<(), String> {
        self.stop()
    }
}

impl Drop for MdnsAdvertisement {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

impl Advertiser for MdnsAdvertiser {
    fn advertise(&self, record: &ServiceRecord) -> Result<Box<dyn Advertisement>, String> {
        let daemon =
            ServiceDaemon::new().map_err(|error| format!("mDNS daemon failed: {error}"))?;
        let info = match service_info(record) {
            Ok(info) => info,
            Err(error) => {
                let _ = shutdown_daemon(daemon);
                return Err(error);
            }
        };
        let fullname = info.get_fullname().to_owned();
        if let Err(error) = daemon.register(info) {
            let _ = shutdown_daemon(daemon);
            return Err(format!("mDNS registration failed for {fullname}: {error}"));
        }
        Ok(Box::new(MdnsAdvertisement {
            daemon: Some(daemon),
            fullname,
        }))
    }
}
