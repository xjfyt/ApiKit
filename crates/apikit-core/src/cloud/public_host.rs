//! Shared static checks for cloud projects and online execution.
//! Host eligibility alone is insufficient. Resolve and verify every address before connecting.
use std::net::IpAddr;

/// Accept well-formed, fully qualified host names as normalized by `url::Host::Domain`.
pub fn eligible_domain(host: &str) -> bool {
    let Some((_, tld)) = host.rsplit_once('.') else {
        return false;
    };
    host.len() <= 253
        && tld.bytes().any(|b| b.is_ascii_alphabetic())
        && !host.bytes().any(|b| b.is_ascii_uppercase())
        && !matches!(
            tld,
            "localhost" | "local" | "localdomain" | "internal" | "lan" | "home" | "arpa" | "onion"
        )
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// Conservative subset of IANA unicast allocations. Review when registries change.
/// <https://www.iana.org/assignments/iana-ipv4-special-registry/>
/// <https://www.iana.org/assignments/iana-ipv6-special-registry/>
/// <https://www.iana.org/assignments/ipv6-unicast-address-assignments/>
/// <https://learn.microsoft.com/en-us/azure/virtual-network/what-is-ip-address-168-63-129-16>
pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !matches!(
            v4.octets(),
            [0 | 10 | 127 | 224.., ..]
                | [100, 64..=127, ..]
                | [168, 63, 129, 16] // Azure platform virtual address
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 0, 0 | 2, _]
                | [192, 31, 196, _]
                | [192, 52, 193, _]
                | [192, 88, 99, _]
                | [192, 168, ..]
                | [192, 175, 48, _]
                | [198, 18 | 19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
        ),
        IpAddr::V6(v6) => match v6.segments() {
            [0x2001, 0xdb8, ..] | [0x2620, 0x4f, 0x8000, ..] => false,
            [
                0x2001,
                0x200..=0xfff | 0x1200..=0x5fff | 0x8000..=0xbfff,
                ..,
            ]
            | [0x2003, 0..=0x3fff, ..]
            | [0x2400..=0x241f | 0x2600..=0x260f | 0x2630..=0x263f, ..]
            | [0x2610 | 0x2620, 0..=0x1ff, ..]
            | [0x2800..=0x280f | 0x2a00..=0x2a1f | 0x2c00..=0x2c0f, ..] => true,
            _ => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_requires_multiple_canonical_labels() {
        for host in [
            "localhost",
            "server",
            "printer.local",
            "device.localhost",
            "vpn.internal",
            "api.lan",
            "host.localdomain",
            "host.home.arpa",
            "app.onion",
            "api..com",
            "-api.example.com",
            "api.example.com.",
            "127.0.0.1",
            "*.example.org",
            "app.LOCAL",
        ] {
            assert!(!eligible_domain(host), "{host}");
        }
        assert!(!eligible_domain(&format!("{}.example.org", "a".repeat(64))));
        for host in [
            "api.example.com",
            "api-2.example.org",
            "xn--fsqu00a.example",
        ] {
            assert!(eligible_domain(host), "{host}");
        }
    }

    #[test]
    fn only_public_unicast_is_eligible() {
        for addr in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.255.255",
            "127.0.0.1",
            "168.63.129.16",
            "169.254.1.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.2.1",
            "192.168.0.1",
            "198.19.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "64:ff9b::1",
            "2001:db8::1",
            "2002::1",
            "2620:4f:8000::1",
            "3fff::1",
            "fc00::1",
            "fe80::1",
            "ff02::1",
        ] {
            assert!(!public(addr.parse().unwrap()), "{addr}");
        }
        for addr in [
            "100.63.255.255",
            "100.128.0.1",
            "172.32.1.2",
            "2606:1234::1",
        ] {
            assert!(public(addr.parse().unwrap()), "{addr}");
        }
    }
}
