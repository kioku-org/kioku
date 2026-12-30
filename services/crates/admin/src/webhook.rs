use std::{net::IpAddr, time::Duration};

use tokio::{net::lookup_host, time::timeout};
use url::{Host, Url};

use crate::error::{ApiError, Result};

const INTERNAL_HOSTS: &[&str] = &[
    "localhost",
    "metadata.google.internal",
    "metadata.amazonaws.com",
    "metadata",
    "api-gateway",
    "admin-api",
    "meeting-api",
    "runtime-api",
    "transcription-collector",
    "redis",
    "postgres",
    "mcp",
    "kioku-server",
    "kioku-worker",
    "kioku-transcription",
];

pub(crate) async fn validate_url(value: &str) -> Result<String> {
    let url =
        Url::parse(value).map_err(|_| ApiError::invalid("Webhook URL must be a valid URL"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ApiError::invalid(
            "Webhook URL must use http or https scheme",
        ));
    }
    if url.as_str().len() > 2083 {
        return Err(ApiError::invalid("Webhook URL is too long"));
    }
    let blocked =
        || ApiError::bad_request("Webhook URL cannot target internal or private networks");
    match url
        .host()
        .ok_or_else(|| ApiError::invalid("Webhook URL must have a valid hostname"))?
    {
        Host::Ipv4(ip) if blocked_ip(ip.into()) => return Err(blocked()),
        Host::Ipv6(ip) if blocked_ip(ip.into()) => return Err(blocked()),
        Host::Ipv4(_) | Host::Ipv6(_) => {}
        Host::Domain(host) => {
            let host = host.trim_end_matches('.');
            if INTERNAL_HOSTS.contains(&host) || host.ends_with(".localhost") {
                return Err(blocked());
            }
            let unresolved = || ApiError::bad_request("Webhook URL hostname could not be resolved");
            let port = url.port_or_known_default().unwrap_or(443);
            let addresses = timeout(Duration::from_secs(5), lookup_host((host, port)))
                .await
                .map_err(|_| unresolved())?
                .map_err(|_| unresolved())?;
            let mut addresses = addresses.peekable();
            if addresses.peek().is_none() {
                return Err(unresolved());
            }
            if addresses.any(|address| blocked_ip(address.ip())) {
                return Err(blocked());
            }
        }
    }
    Ok(url.into())
}

fn blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            ip.octets()[0] == 0
                || ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_broadcast()
        }
        IpAddr::V6(ip) => {
            ip.to_ipv4_mapped()
                .is_some_and(|address| blocked_ip(address.into()))
                || ip.is_unspecified()
                || ip.is_loopback()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.is_multicast()
        }
    }
}
