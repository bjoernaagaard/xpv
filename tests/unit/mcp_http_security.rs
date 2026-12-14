use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

use http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use rmcp::ServerHandler as _;
use rmcp::task_manager::TaskManager;

use super::root::{ProjectPolicy, ProjectRoot};
use super::{
    AuthMode, HostPolicy, XpvMcpServer, check_wildcard_host_header, is_loopback_authority,
    is_loopback_host, is_wildcard_host, parse_csv_env, resolve_http_security,
};

fn must_ok<T, E: std::fmt::Display>(res: Result<T, E>, context: &str) -> T {
    match res {
        Ok(value) => value,
        Err(err) => panic!("{context}: {err}"),
    }
}

#[test]
fn loopback_host_boundary_table() {
    let cases = [
        ("localhost", true),
        ("LOCALHOST", true),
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
fn csv_env_boundary_table() {
    assert_eq!(parse_csv_env(None), Vec::<String>::new(), "None csv");
    assert_eq!(
        parse_csv_env(Some(" ,  , ")),
        Vec::<String>::new(),
        "blank csv"
    );
    assert_eq!(
        parse_csv_env(Some(" a.ts.net , , b.ts.net:8000 ")),
        vec!["a.ts.net".to_owned(), "b.ts.net:8000".to_owned()],
        "trimmed csv"
    );
}

#[test]
fn resolve_http_security_no_token_table() {
    let loopback_no_token = must_ok(
        resolve_http_security("127.0.0.1", &[], &[], AuthMode::None),
        "loopback without token should succeed",
    );
    assert!(
        loopback_no_token.enforce_origin,
        "origin validation must be enforced on loopback without token"
    );
    assert_eq!(
        loopback_no_token.host_policy,
        HostPolicy::Static(vec![
            "localhost".to_owned(),
            "127.0.0.1".to_owned(),
            "::1".to_owned(),
        ]),
        "loopback without token must allow only loopback hosts"
    );

    assert!(
        resolve_http_security(
            "127.0.0.1",
            &["remote.example".to_owned()],
            &[],
            AuthMode::None
        )
        .is_err(),
        "non-loopback allowed_hosts without auth token must be rejected"
    );

    assert!(
        resolve_http_security("100.103.59.101", &[], &[], AuthMode::None).is_err(),
        "non-loopback bind without auth token must be rejected"
    );
}

#[test]
fn resolve_http_security_with_token_table() {
    let specific_remote = must_ok(
        resolve_http_security("100.103.59.101", &[], &[], AuthMode::BearerToken),
        "specific remote host with token should succeed",
    );
    assert!(
        specific_remote.enforce_origin,
        "origin validation must stay enabled with token"
    );
    assert_eq!(
        specific_remote.host_policy,
        HostPolicy::Static(vec![
            "localhost".to_owned(),
            "127.0.0.1".to_owned(),
            "::1".to_owned(),
            "100.103.59.101".to_owned(),
        ]),
        "specific non-loopback bind must add bind host to static allowlist"
    );

    let ipv6_remote = must_ok(
        resolve_http_security("[fd7a:115c:a1e0::1]", &[], &[], AuthMode::BearerToken),
        "ipv6 remote host with token should succeed",
    );
    assert_eq!(
        ipv6_remote.host_policy,
        HostPolicy::Static(vec![
            "localhost".to_owned(),
            "127.0.0.1".to_owned(),
            "::1".to_owned(),
            "fd7a:115c:a1e0::1".to_owned(),
        ]),
        "bracketed ipv6 bind host must normalize without brackets"
    );

    let wildcard = must_ok(
        resolve_http_security(
            "0.0.0.0",
            &["homelab.ts.net".to_owned()],
            &["https://trusted.example:443".to_owned()],
            AuthMode::BearerToken,
        ),
        "wildcard bind with token should succeed",
    );
    assert!(wildcard.enforce_origin, "wildcard must enforce origin");
    assert_eq!(
        wildcard.allowed_origins,
        vec!["https://trusted.example:443".to_owned()],
        "configured origins must be preserved"
    );
    assert_eq!(
        wildcard.host_policy,
        HostPolicy::WildcardWithLocalIp {
            extra_hosts: vec!["homelab.ts.net".to_owned()],
        },
        "wildcard bind with token must use WildcardWithLocalIp policy"
    );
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
            let val = must_ok(HeaderValue::from_str(raw), "valid header bytes");
            headers.insert(header::HOST, val);
        }
        let actual =
            check_wildcard_host_header(&uri, &headers, local_ip, &extra).map_err(|(s, _)| s);
        assert_eq!(actual, expected, "wildcard Host case {label:?}");
    }
}

#[test]
fn property_no_token_never_admits_non_loopback_host() {
    let bind_hosts = [
        "127.0.0.1",
        "localhost",
        "::1",
        "[::1]",
        "0.0.0.0",
        "::",
        "100.103.59.101",
        "evil.example",
    ];
    let extras: [&[&str]; 4] = [
        &[],
        &["localhost:8080"],
        &["127.0.0.1:8080", "remote.example"],
        &["0.0.0.0"],
    ];
    for bind in bind_hosts {
        for extra_slice in extras {
            let extra: Vec<String> = extra_slice.iter().map(|s| (*s).to_owned()).collect();
            if let Ok(policy) = resolve_http_security(bind, &extra, &[], AuthMode::None) {
                assert!(policy.enforce_origin, "enforce_origin must hold for {bind}");
                match policy.host_policy {
                    HostPolicy::Static(hosts) => {
                        for h in hosts {
                            assert!(
                                is_loopback_authority(&h),
                                "non-loopback host {h:?} admitted without token for bind={bind:?} extra={extra:?}"
                            );
                        }
                    }
                    HostPolicy::WildcardWithLocalIp { .. } => {
                        panic!(
                            "WildcardWithLocalIp must never be granted without token (bind={bind:?})"
                        );
                    }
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
            must_ok(HeaderValue::from_str(&host_value), "valid host header"),
        );
        assert!(
            check_wildcard_host_header(&uri, &ok_headers, local_ip, &[]).is_ok(),
            "own local_ip {local_ip} should be accepted"
        );
        for foreign in foreign_hosts {
            let mut bad_headers = HeaderMap::new();
            bad_headers.insert(
                header::HOST,
                must_ok(HeaderValue::from_str(foreign), "valid foreign header"),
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

#[test]
fn server_handler_get_tool_boundary_table() {
    let cwd = must_ok(std::env::current_dir(), "current dir");
    let root = must_ok(ProjectRoot::at(&cwd), "project root at cwd");
    let server = XpvMcpServer::new(
        Arc::new(ProjectPolicy::Fixed(root)),
        Arc::new(TaskManager::new()),
    );
    let cases = [
        ("look_inspect", true),
        ("look_compare", true),
        ("book_rule", true),
        ("starter_init", true),
        ("color_check", true),
        ("sidecar", true),
        ("", false),
        ("unknown", false),
        ("LOOK_INSPECT", false),
    ];
    for (name, expected_present) in cases {
        let got = server.get_tool(name);
        assert_eq!(
            got.is_some(),
            expected_present,
            "ServerHandler::get_tool({name:?}) presence mismatch"
        );
        if let Some(tool) = got {
            assert_eq!(
                tool.name.as_ref(),
                name,
                "get_tool({name:?}) returned mismatched tool name"
            );
            assert!(
                !tool.input_schema.contains_key("title"),
                "get_tool({name:?}) input_schema must come from schema_for_input without top-level title"
            );
        }
    }
}
