use axum::extract::{ConnectInfo, Request};
use axum::http::{HeaderMap, Method, header};
use std::net::SocketAddr;

pub(crate) fn allowed(request: &Request) -> bool {
    allowed_for_peer(request, peer_is_loopback(request))
}

fn peer_is_loopback(request: &Request) -> bool {
    request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|peer| peer.0.ip().is_loopback())
}

fn allowed_for_peer(request: &Request, peer_is_loopback: bool) -> bool {
    let headers = request.headers();
    if !peer_is_loopback || came_through_proxy(headers) {
        return false;
    }
    // With no forwarding header left to trust, the Host header names the served origin.
    let Some(served_origin) = crate::request_origin::served_origin_with_proxy(headers, false)
    else {
        return false;
    };
    if !crate::request_origin::origin_is_loopback(&served_origin) {
        return false;
    }
    let websocket = headers
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    // CORS can make reads visible to other sites. A loopback network peer is
    // not sufficient proof that the initiating browser page is local.
    if matches!(request.method(), &Method::GET | &Method::HEAD)
        && !websocket
        && !headers.contains_key(header::ORIGIN)
        && !headers.contains_key(header::REFERER)
    {
        return true;
    }
    crate::request_origin::source_origin(headers).is_some_and(|source| {
        source == served_origin && crate::request_origin::origin_is_loopback(&source)
    })
}

/// A `cccc` command of the user this Web runs for: it shows that it read the key in this home's
/// private runtime record, which changes with every start of the Web. It may make only the changes
/// that those commands make through the Web, never touch access tokens, sessions or remote access.
/// Requests with forwarding headers do not qualify.
pub(crate) fn local_command(request: &Request, bearer: &str, client_key: &str) -> bool {
    use cccc_core::web_runtime_proof::{LOCAL_CLIENT, verify};
    peer_is_loopback(request)
        && !came_through_proxy(request.headers())
        && request.method() == Method::POST
        && command_change(request.uri().path())
        && verify(client_key, LOCAL_CLIENT, bearer)
}

/// The changes that `cccc im`, `cccc space auth` and `cccc update` make. What they read is open to this
/// computer without a credential.
fn command_change(path: &str) -> bool {
    let space_sign_in = path
        .strip_prefix("/api/v1/space/providers/")
        .and_then(|rest| rest.strip_suffix("/auth"))
        .is_some_and(|provider| !provider.is_empty() && !provider.contains('/'));
    space_sign_in
        || matches!(
            path,
            "/api/im/set"
                | "/api/im/unset"
                | "/api/im/start"
                | "/api/im/stop"
                | "/api/im/bind"
                | "/api/im/pending/reject"
                | "/api/im/revoke"
                | "/api/v1/update/start"
        )
}

/// A write from a program on this computer that is not a browser: it sends neither Origin nor
/// Referer. It is refused like any unproven caller; this only picks the words of the refusal.
pub(crate) fn loopback_script_write(request: &Request) -> bool {
    let headers = request.headers();
    peer_is_loopback(request)
        && !came_through_proxy(headers)
        && !matches!(request.method(), &Method::GET | &Method::HEAD)
        && !headers.contains_key(header::ORIGIN)
        && !headers.contains_key(header::REFERER)
        && crate::request_origin::served_origin_with_proxy(headers, false)
            .is_some_and(|origin| crate::request_origin::origin_is_loopback(&origin))
}

/// A reverse proxy on this computer also connects from loopback, and it can pass on a Host
/// header that the remote browser chose. The headers proxies add are the only sign that the
/// browser may be elsewhere, so any of them withholds local access, whatever its value.
fn came_through_proxy(headers: &HeaderMap) -> bool {
    headers.keys().any(|name| {
        let name = name.as_str();
        name == "forwarded"
            || name == "x-real-ip"
            || name == "cf-connecting-ip"
            || name.starts_with("x-forwarded-")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::HeaderValue;

    #[test]
    fn local_access_requires_both_a_loopback_peer_and_served_origin() {
        let local = Request::builder()
            .uri("/api/v1/groups")
            .header(header::HOST, "127.0.0.1:8848")
            .body(Body::empty())
            .expect("request");
        assert!(allowed_for_peer(&local, true));
        assert!(!allowed_for_peer(&local, false));

        let public = Request::builder()
            .uri("/api/v1/groups")
            .header(header::HOST, "cccc.example")
            .body(Body::empty())
            .expect("request");
        assert!(!allowed_for_peer(&public, true));
    }

    #[test]
    fn local_writes_and_websockets_require_a_same_origin_loopback_source() {
        for upgrade in [None, Some("websocket")] {
            let mut request = Request::builder()
                .method(if upgrade.is_some() {
                    Method::GET
                } else {
                    Method::POST
                })
                .uri("/api/v1/groups")
                .header(header::HOST, "localhost:8848");
            if let Some(upgrade) = upgrade {
                request = request.header(header::UPGRADE, upgrade);
            }
            let missing_origin = request.body(Body::empty()).expect("request");
            assert!(!allowed_for_peer(&missing_origin, true));
        }

        let local_write = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/groups")
            .header(header::HOST, "localhost:8848")
            .header(header::ORIGIN, "http://localhost:8848")
            .body(Body::empty())
            .expect("request");
        assert!(allowed_for_peer(&local_write, true));
    }

    #[test]
    fn only_a_loopback_write_without_browser_headers_reads_as_a_script() {
        let request = |method: Method, origin: Option<&str>, forwarded_for: Option<&str>| {
            let mut builder = Request::builder()
                .method(method)
                .uri("/api/v1/groups")
                .header(header::HOST, "127.0.0.1:8848");
            if let Some(origin) = origin {
                builder = builder.header(header::ORIGIN, origin);
            }
            if let Some(forwarded_for) = forwarded_for {
                builder = builder.header("x-forwarded-for", forwarded_for);
            }
            let mut request = builder.body(Body::empty()).expect("request");
            request
                .extensions_mut()
                .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50000))));
            request
        };
        assert!(loopback_script_write(&request(Method::POST, None, None)));
        assert!(!loopback_script_write(&request(Method::GET, None, None)));
        assert!(!loopback_script_write(&request(
            Method::POST,
            Some("https://evil.example"),
            None
        )));
        assert!(!loopback_script_write(&request(
            Method::POST,
            None,
            Some("127.0.0.1")
        )));
    }

    #[test]
    fn a_command_must_come_from_this_computer() {
        use cccc_core::web_runtime_proof::{LOCAL_CLIENT, sign};
        let credential = sign("key", LOCAL_CLIENT).expect("credential");
        for (peer, method, path, expected) in [
            ([127, 0, 0, 1], Method::POST, "/api/im/start", true),
            ([127, 0, 0, 1], Method::POST, "/api/im/bind", true),
            ([127, 0, 0, 1], Method::POST, "/api/im/pending/reject", true),
            ([127, 0, 0, 1], Method::POST, "/api/im/revoke", true),
            (
                [127, 0, 0, 1],
                Method::POST,
                "/api/v1/space/providers/notebooklm/auth",
                true,
            ),
            (
                [127, 0, 0, 1],
                Method::POST,
                "/api/v1/space/providers/notebooklm/credential",
                false,
            ),
            ([127, 0, 0, 1], Method::PUT, "/api/im/start", false),
            ([192, 0, 2, 7], Method::POST, "/api/im/start", false),
        ] {
            let mut request = Request::builder()
                .method(&method)
                .uri(path)
                .header(header::HOST, "127.0.0.1:8848")
                .body(Body::empty())
                .expect("request");
            request
                .extensions_mut()
                .insert(ConnectInfo(SocketAddr::from((peer, 50000))));
            let accepted = local_command(&request, &credential, "key");
            assert_eq!(accepted, expected, "{peer:?} {method} {path}");
            assert!(!local_command(&request, &credential, "another key"));
        }
    }

    #[test]
    fn a_loopback_host_with_any_forwarding_header_is_not_local() {
        type HeaderPair<'a> = (&'a str, &'a [u8]);
        let cases: &[(&str, &[HeaderPair<'_>])] = &[
            (
                "remote X-Forwarded-For",
                &[("x-forwarded-for", b"203.0.113.10")],
            ),
            (
                "loopback X-Forwarded-For",
                &[("x-forwarded-for", b"127.0.0.1")],
            ),
            (
                "loopback chains in both forms",
                &[
                    ("x-forwarded-for", b"127.0.0.1, ::1"),
                    ("forwarded", b"for=127.0.0.1, for=\"[::1]:8443\""),
                ],
            ),
            ("empty X-Forwarded-For", &[("x-forwarded-for", b"")]),
            (
                "unreadable X-Forwarded-For",
                &[("x-forwarded-for", b"\xff")],
            ),
            ("loopback X-Real-IP", &[("x-real-ip", b"127.0.0.1")]),
            (
                "loopback CF-Connecting-IP",
                &[("cf-connecting-ip", b"127.0.0.1")],
            ),
            (
                "Forwarded with a remote client",
                &[(
                    "forwarded",
                    b"for=203.0.113.10;proto=http;host=127.0.0.1:8848",
                )],
            ),
            (
                "Forwarded host only",
                &[("forwarded", b"host=127.0.0.1:8848")],
            ),
            (
                "X-Forwarded-Host only",
                &[("x-forwarded-host", b"127.0.0.1:8848")],
            ),
            ("X-Forwarded-Proto only", &[("x-forwarded-proto", b"http")]),
            (
                "X-Forwarded-Prefix only",
                &[("x-forwarded-prefix", b"/cccc")],
            ),
            (
                "earlier guide example",
                &[
                    ("x-forwarded-host", b"127.0.0.1:8848"),
                    ("x-forwarded-proto", b"http"),
                ],
            ),
            (
                "current guide example",
                &[
                    ("x-forwarded-host", b"127.0.0.1:8848"),
                    ("x-forwarded-proto", b"http"),
                    ("x-real-ip", b"203.0.113.10"),
                    ("x-forwarded-for", b"203.0.113.10"),
                ],
            ),
        ];
        for (case, headers) in cases {
            for (method, origin) in [
                (Method::GET, None),
                (Method::POST, Some("http://127.0.0.1:8848")),
            ] {
                // The Host header is what a proxy passes on from the browser.
                let mut builder = Request::builder()
                    .method(method.clone())
                    .uri("/api/v1/groups")
                    .header(header::HOST, "127.0.0.1:8848");
                if let Some(origin) = origin {
                    builder = builder.header(header::ORIGIN, origin);
                }
                for (name, value) in *headers {
                    builder = builder
                        .header(*name, HeaderValue::from_bytes(value).expect("header value"));
                }
                let request = builder.body(Body::empty()).expect("request");
                assert!(!allowed_for_peer(&request, true), "{case}: {method}");
            }
        }
    }
}
