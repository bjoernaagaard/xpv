use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use super::{
    AuthMode, HostPolicy, check_wildcard_host_header, is_loopback_host, is_wildcard_host,
    resolve_http_security,
};
use http::{HeaderMap, HeaderValue, StatusCode, Uri, header};

#[test]
fn loopback_host_boundary_table() {
    let cases = [
        ("localhost", true),
        ("LOCALHOST", true),
        ("localhost.", false),
        (" 127.0.0.1 ", true),
        ("127.255.255.254", true),
        ("::1", true),
        ("[::1]", true),
        ("::ffff:127.0.0.1", true),
        ("[::ffff:127.0.0.1]", true),
        ("0.0.0.0", false),
        ("::", false),
        ("[::]", false),
        ("100.103.59.101", false),
        ("localhost.evil.example", false),
        ("127.0.0.1.evil.example", false),
        ("", false),
    ];
    for (host, expected) in cases {
        assert_eq!(
            is_loopback_host(host),
            expected,
            "is_loopback_host({host:?}) mismatch"
        );
    }
}

#[test]
fn wildcard_host_boundary_table() {
    let cases = [
        ("0.0.0.0", true),
        ("::ffff:0.0.0.0", true),
        ("::", true),
        ("[::]", true),
        ("127.0.0.1", false),
        ("::1", false),
        ("localhost", false),
        ("100.103.59.101", false),
        ("", false),
    ];
    for (host, expected) in cases {
        assert_eq!(
            is_wildcard_host(host),
            expected,
            "is_wildcard_host({host:?}) mismatch"
        );
    }
}

#[test]
fn static_host_admission_boundaries() {
    for (bind, auth, admitted) in [
        ("127.0.0.1", AuthMode::None, "localhost"),
        ("100.103.59.101", AuthMode::BearerToken, "100.103.59.101"),
        (
            "[fd7a:115c:a1e0::1]",
            AuthMode::BearerToken,
            "fd7a:115c:a1e0::1",
        ),
    ] {
        let policy = resolve_http_security(bind, &[], &[], auth).expect(bind);
        let HostPolicy::Static(hosts) = policy.host_policy else {
            panic!("unexpected wildcard for {bind}")
        };
        assert!(
            hosts.iter().any(|h| h == admitted),
            "{bind} must admit {admitted}"
        );
        assert!(
            !hosts.iter().any(|h| h == "0.0.0.0" || h == "::"),
            "{bind} must not trust a wildcard"
        );
    }
}

#[test]
fn request_authority_boundaries() {
    let extra = [
        "  One.Example:8443  ",
        "one.example:8443",
        "ONE.example:8443",
    ]
    .map(String::from);
    let policy = resolve_http_security("::", &extra, &[], AuthMode::BearerToken)
        .expect("authenticated IPv6 wildcard");
    let HostPolicy::WildcardWithLocalIp { extra_hosts } = policy.host_policy else {
        panic!("expected per-interface host validation")
    };
    let uri = Uri::from_static("https://ONE.example:8443/mcp");
    for (case, host, expected) in [
        ("URI authority", None, Ok(())),
        ("mixed case", Some(&b"One.EXAMPLE:8443"[..]), Ok(())),
        (
            "duplicate entries still pin port",
            Some(b"one.example:8080"),
            Err(StatusCode::FORBIDDEN),
        ),
        (
            "Host overrides URI",
            Some(b"other.example"),
            Err(StatusCode::FORBIDDEN),
        ),
        ("invalid bytes", Some(b"\xff"), Err(StatusCode::BAD_REQUEST)),
    ] {
        let mut headers = HeaderMap::new();
        if let Some(raw) = host {
            headers.insert(header::HOST, HeaderValue::from_bytes(raw).expect(case));
        }
        let got =
            check_wildcard_host_header(&uri, &headers, Ipv6Addr::LOCALHOST.into(), &extra_hosts);
        assert_eq!(got.map_err(|(code, _)| code), expected, "{case}");
    }
}

type WildcardHostCase<'a> = (&'a str, Option<&'a str>, IpAddr, Result<(), StatusCode>);

#[test]
fn wildcard_host_header_boundary_table() {
    let tailnet_v4 = IpAddr::V4(Ipv4Addr::new(100, 103, 59, 101));
    let mapped_v6 = IpAddr::V6(Ipv4Addr::new(100, 103, 59, 101).to_ipv6_mapped());
    let extra = vec!["homelab.ts.net".to_owned(), "pinned.ts.net:8443".to_owned()];
    let uri = Uri::from_static("/mcp");

    let cases: [WildcardHostCase<'_>; 12] = [
        (
            "tailnet ip with port",
            Some("100.103.59.101:8000"),
            tailnet_v4,
            Ok(()),
        ),
        (
            "tailnet ip via ipv4-mapped ipv6",
            Some("100.103.59.101:8000"),
            mapped_v6,
            Ok(()),
        ),
        ("loopback ipv4", Some("127.0.0.1:8000"), tailnet_v4, Ok(())),
        ("loopback name", Some("localhost:8000"), tailnet_v4, Ok(())),
        ("loopback ipv6", Some("[::1]:8000"), tailnet_v4, Ok(())),
        (
            "extra host any port",
            Some("homelab.ts.net:9999"),
            tailnet_v4,
            Ok(()),
        ),
        (
            "extra host pinned port match",
            Some("pinned.ts.net:8443"),
            tailnet_v4,
            Ok(()),
        ),
        (
            "extra host pinned port mismatch",
            Some("pinned.ts.net:9999"),
            tailnet_v4,
            Err(StatusCode::FORBIDDEN),
        ),
        (
            "spoofed dns rebinding domain",
            Some("evil.example:8000"),
            tailnet_v4,
            Err(StatusCode::FORBIDDEN),
        ),
        (
            "other tailnet ip",
            Some("100.103.59.102:8000"),
            tailnet_v4,
            Err(StatusCode::FORBIDDEN),
        ),
        (
            "missing host",
            None,
            tailnet_v4,
            Err(StatusCode::BAD_REQUEST),
        ),
        (
            "malformed host",
            Some("bad host!"),
            tailnet_v4,
            Err(StatusCode::BAD_REQUEST),
        ),
    ];

    for (label, host_header, local_ip, expected) in cases {
        let mut headers = HeaderMap::new();
        if let Some(raw) = host_header {
            let val = HeaderValue::from_str(raw).expect("valid header bytes");
            headers.insert(header::HOST, val);
        }
        let actual =
            check_wildcard_host_header(&uri, &headers, local_ip, &extra).map_err(|(s, _)| s);
        assert_eq!(actual, expected, "wildcard Host case {label:?}");
    }
}

#[test]
fn property_no_token_never_admits_non_loopback_host() {
    for octet in 0..=255 {
        let ip = Ipv4Addr::new(octet, 1, 2, 3);
        let loopback = ip.is_loopback();
        for host in [ip.to_string(), format!("[{}]", ip.to_ipv6_mapped())] {
            let bind = resolve_http_security(&host, &[], &[], AuthMode::None);
            assert_eq!(bind.is_ok(), loopback, "bind {host}");
            let configured = ["localhost".to_owned(), format!("{host}:8080")];
            let allowed = resolve_http_security("localhost", &configured, &[], AuthMode::None);
            assert_eq!(allowed.is_ok(), loopback, "allowed {host}");
            for policy in [bind, allowed].into_iter().flatten() {
                let HostPolicy::Static(hosts) = policy.host_policy else {
                    panic!("unauthenticated wildcard for {host}");
                };
                for entry in hosts {
                    let ip = entry
                        .parse::<IpAddr>()
                        .or_else(|_| entry.parse::<std::net::SocketAddr>().map(|addr| addr.ip()));
                    assert!(
                        entry.eq_ignore_ascii_case("localhost")
                            || ip.is_ok_and(|addr| addr.to_canonical().is_loopback()),
                        "unauthenticated {host} admitted {entry}"
                    );
                }
            }
        }
    }
}

#[test]
fn property_wildcard_accepts_own_interface_and_refuses_foreign_domains() {
    let uri = Uri::from_static("/mcp");
    let local_ips = [
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
        IpAddr::V4(Ipv4Addr::new(100, 103, 59, 101)),
        IpAddr::V6(Ipv6Addr::new(0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 1)),
    ];
    let foreign_hosts = [
        "evil.example",
        "evil.example:8000",
        "localhost.evil.example",
        "127.0.0.1.nip.io",
        "100.103.59.102:8000",
    ];
    for local_ip in local_ips {
        let host_value = match local_ip {
            IpAddr::V4(v4) => format!("{v4}:8000"),
            IpAddr::V6(v6) => format!("[{v6}]:8000"),
        };
        let mut ok_headers = HeaderMap::new();
        ok_headers.insert(
            header::HOST,
            HeaderValue::from_str(&host_value).expect("valid host header"),
        );
        assert!(
            check_wildcard_host_header(&uri, &ok_headers, local_ip, &[]).is_ok(),
            "own local_ip {local_ip} should be accepted"
        );
        for foreign in foreign_hosts {
            let mut bad_headers = HeaderMap::new();
            bad_headers.insert(
                header::HOST,
                HeaderValue::from_str(foreign).expect("valid foreign header"),
            );
            let res = check_wildcard_host_header(&uri, &bad_headers, local_ip, &[]);
            assert_eq!(
                res.map_err(|(s, _)| s),
                Err(StatusCode::FORBIDDEN),
                "foreign host {foreign} on {local_ip} must return 403"
            );
        }
    }
}
