//! The address put in the ICE candidate.

use std::net::IpAddr;

/// The host part of a `Host` header: no port, no IPv6 brackets.
pub fn host_of(header: &str) -> &str {
    let h = header.trim();
    if let Some(rest) = h.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    h.rsplit_once(':').map_or(h, |(host, _)| host)
}

/// `WEBRTC_HOST` when set, else the request's host. Names go through
/// `resolve`; an IPv4 address is preferred because Docker publishes UDP
/// ports on IPv4.
pub fn candidate_ip(
    webrtc_host: Option<&str>,
    host_header: Option<&str>,
    resolve: impl Fn(&str) -> Vec<IpAddr>,
) -> Option<IpAddr> {
    let host = match webrtc_host {
        Some(h) => h.trim(),
        None => host_of(host_header?),
    };
    if host.is_empty() {
        return None;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(ip);
    }
    let ips = resolve(host);
    ips.iter().find(|i| i.is_ipv4()).or(ips.first()).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn no_dns(name: &str) -> Vec<IpAddr> {
        panic!("unexpected lookup of {name}")
    }

    #[test]
    fn host_header_forms() {
        assert_eq!(host_of("localhost:6080"), "localhost");
        assert_eq!(host_of("localhost"), "localhost");
        assert_eq!(host_of("10.0.0.2:80"), "10.0.0.2");
        assert_eq!(host_of("[::1]:6080"), "::1");
        assert_eq!(host_of("[fe80::1]"), "fe80::1");
        assert_eq!(host_of(" Desk.Example:443 "), "Desk.Example");
    }

    #[test]
    fn ip_literals_skip_the_resolver() {
        assert_eq!(
            candidate_ip(None, Some("192.168.1.5:6080"), no_dns),
            Some(ip("192.168.1.5"))
        );
        assert_eq!(
            candidate_ip(None, Some("[::1]:6080"), no_dns),
            Some(ip("::1"))
        );
    }

    #[test]
    fn names_prefer_ipv4() {
        let dns = |n: &str| {
            assert_eq!(n, "localhost");
            vec![ip("::1"), ip("127.0.0.1")]
        };
        assert_eq!(
            candidate_ip(None, Some("localhost:6080"), dns),
            Some(ip("127.0.0.1"))
        );
        let v6 = |_: &str| vec![ip("2001:db8::7")];
        assert_eq!(
            candidate_ip(None, Some("desk"), v6),
            Some(ip("2001:db8::7"))
        );
        assert_eq!(candidate_ip(None, Some("nowhere"), |_| vec![]), None);
    }

    #[test]
    fn override_wins() {
        assert_eq!(
            candidate_ip(Some("203.0.113.9"), Some("proxy.example"), no_dns),
            Some(ip("203.0.113.9"))
        );
        let dns = |n: &str| {
            assert_eq!(n, "desk.example");
            vec![ip("198.51.100.4")]
        };
        assert_eq!(
            candidate_ip(Some("desk.example"), Some("10.0.0.2"), dns),
            Some(ip("198.51.100.4"))
        );
    }

    #[test]
    fn no_host_at_all() {
        assert_eq!(candidate_ip(None, None, no_dns), None);
        assert_eq!(candidate_ip(None, Some(""), no_dns), None);
    }
}
