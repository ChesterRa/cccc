use std::time::{SystemTime, UNIX_EPOCH};

use cookie::Cookie;
use reqwest::header::{HeaderValue, SET_COOKIE};
use serde_json::{Value, json};

use crate::error::{Error, Result};

pub(crate) fn merge_response(
    storage: &mut Value,
    response: &reqwest::blocking::Response,
) -> Result<()> {
    let host = response.url().host_str().unwrap_or(".google.com");
    merge_set_cookie_values(storage, host, response.headers().get_all(SET_COOKIE).iter())
}

fn merge_set_cookie_values<'a>(
    storage: &mut Value,
    host: &str,
    values: impl IntoIterator<Item = &'a HeaderValue>,
) -> Result<()> {
    let cookies = storage
        .get_mut("cookies")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| Error::InvalidCredential("storage state is missing cookies".into()))?;
    for header in values {
        let raw = header
            .to_str()
            .map_err(|error| Error::InvalidCredential(error.to_string()))?;
        let parsed = Cookie::parse(raw.to_owned())
            .map_err(|error| Error::InvalidCredential(error.to_string()))?;
        let domain = cookie_domain(&parsed, host);
        let path = parsed.path().unwrap_or("/").to_owned();
        if parsed.max_age().is_some_and(|age| age.whole_seconds() <= 0) {
            cookies.retain(|value| !matches_cookie(value, &parsed, &domain, &path));
            continue;
        }
        if let Some(existing) = cookies
            .iter_mut()
            .find(|value| matches_cookie(value, &parsed, &domain, &path))
        {
            existing["value"] = json!(parsed.value());
            existing["secure"] = json!(parsed.secure().unwrap_or(false));
            existing["httpOnly"] = json!(parsed.http_only().unwrap_or(false));
            existing["expires"] = json!(cookie_expiry(&parsed));
        } else {
            cookies.push(json!({
                "name":parsed.name(), "value":parsed.value(), "domain":domain,
                "path":path, "secure":parsed.secure().unwrap_or(false),
                "httpOnly":parsed.http_only().unwrap_or(false),
                "expires":cookie_expiry(&parsed)
            }));
        }
    }
    Ok(())
}

fn cookie_domain(parsed: &Cookie<'_>, host: &str) -> String {
    match parsed
        .domain()
        .map(|value| value.trim().trim_start_matches('.').trim_end_matches('.'))
        .filter(|value| !value.is_empty())
    {
        Some(domain) => format!(".{}", domain.to_ascii_lowercase()),
        None => host.trim().trim_end_matches('.').to_ascii_lowercase(),
    }
}

fn matches_cookie(value: &Value, parsed: &Cookie<'_>, domain: &str, path: &str) -> bool {
    value["name"] == parsed.name()
        && value["domain"].as_str().is_some_and(|stored| {
            stored
                .trim()
                .trim_end_matches('.')
                .eq_ignore_ascii_case(domain)
        })
        && value["path"].as_str().unwrap_or("/") == path
}

fn cookie_expiry(cookie: &Cookie<'_>) -> f64 {
    if let Some(max_age) = cookie.max_age() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |duration| duration.as_secs_f64());
        return now + max_age.whole_seconds() as f64;
    }
    cookie
        .expires_datetime()
        .map_or(-1.0, |expires| expires.unix_timestamp() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn storage() -> Value {
        json!({"cookies":[
            {"name":"SID","value":"old","domain":".google.com","path":"/","secure":true,"httpOnly":true},
            {"name":"SID","value":"scoped","domain":".google.com","path":"/other"}
        ]})
    }

    #[test]
    fn updates_only_matching_cookie_scope() {
        let mut state = storage();
        let header =
            HeaderValue::from_static("SID=new; Domain=.google.com; Path=/; Secure; HttpOnly");
        merge_set_cookie_values(&mut state, "notebooklm.google.com", [&header])
            .expect("merge cookie");
        assert_eq!(state["cookies"][0]["value"], "new");
        assert_eq!(state["cookies"][0]["expires"], -1.0);
        assert_eq!(state["cookies"][1]["value"], "scoped");
    }

    #[test]
    fn removes_expired_cookie() {
        let mut state = storage();
        let header = HeaderValue::from_static("SID=gone; Domain=.google.com; Path=/; Max-Age=0");
        merge_set_cookie_values(&mut state, "notebooklm.google.com", [&header])
            .expect("merge cookie");
        assert_eq!(state["cookies"].as_array().expect("cookie array").len(), 1);
        assert_eq!(state["cookies"][0]["path"], "/other");
    }

    #[test]
    fn appends_host_only_cookie_without_overwriting_domain_cookie() {
        let mut state = storage();
        let header = HeaderValue::from_static("SID=host; Path=/");
        merge_set_cookie_values(&mut state, "notebooklm.google.com", [&header])
            .expect("merge cookie");
        let cookies = state["cookies"].as_array().expect("cookie array");
        assert_eq!(cookies.len(), 3);
        assert_eq!(cookies[2]["domain"], "notebooklm.google.com");
    }

    #[test]
    fn preserves_domain_scope_for_new_set_cookie_headers() {
        let mut state = json!({"cookies": []});
        let dotted = HeaderValue::from_static("SIDCC=dotted; Domain=.google.com; Path=/; Secure");
        let bare = HeaderValue::from_static("NID=bare; Domain=GOOGLE.COM; Path=/; Secure");
        merge_set_cookie_values(&mut state, "accounts.google.com", [&dotted, &bare])
            .expect("merge domain cookies");
        let cookies = state["cookies"].as_array().expect("cookie array");
        assert_eq!(cookies.len(), 2);
        assert_eq!(cookies[0]["domain"], ".google.com");
        assert_eq!(cookies[1]["domain"], ".google.com");

        let raw = serde_json::to_string(&state).expect("serialize storage");
        let (_, header, _) =
            crate::auth::parse_storage(&raw, "notebook.google.com", "/").expect("auth header");
        assert_eq!(header, "SIDCC=dotted; NID=bare");
    }

    #[test]
    fn keeps_an_undotted_parent_record_and_adds_the_domain_cookie_beside_it() {
        let mut state = json!({"cookies":[
            {"name":"NEWC","value":"old","domain":"google.com","path":"/"}
        ]});
        let header = HeaderValue::from_static("NEWC=new; Domain=.google.com; Path=/; Secure");
        merge_set_cookie_values(&mut state, "accounts.google.com", [&header])
            .expect("merge cookie");
        let cookies = state["cookies"].as_array().expect("cookie array");
        assert_eq!(cookies.len(), 2);
        assert_eq!(
            cookies[0],
            json!({"name":"NEWC","value":"old","domain":"google.com","path":"/"})
        );
        assert_eq!(cookies[1]["domain"], ".google.com");
        assert_eq!(cookies[1]["value"], "new");

        let raw = serde_json::to_string(&state).expect("serialize storage");
        let (_, header, _) =
            crate::auth::parse_storage(&raw, "notebook.google.com", "/").expect("auth header");
        assert_eq!(header, "NEWC=new");
    }

    #[test]
    fn updates_and_removes_only_the_matching_host_only_or_domain_scope() {
        let both = || {
            json!({"cookies":[
                {"name":"SID","value":"wide","domain":".notebook.google.com","path":"/"},
                {"name":"SID","value":"host","domain":"notebook.google.com","path":"/"}
            ]})
        };
        let merge = |state: &mut Value, header: &'static str| {
            let header = HeaderValue::from_static(header);
            merge_set_cookie_values(state, "notebook.google.com", [&header]).expect("merge cookie");
        };
        let values = |state: &Value| {
            state["cookies"]
                .as_array()
                .expect("cookie array")
                .iter()
                .map(|cookie| cookie["value"].as_str().unwrap_or_default().to_owned())
                .collect::<Vec<_>>()
        };

        let mut state = both();
        merge(&mut state, "SID=host2; Path=/");
        assert_eq!(values(&state), ["wide", "host2"]);
        merge(&mut state, "SID=wide2; Domain=notebook.google.com; Path=/");
        assert_eq!(values(&state), ["wide2", "host2"]);

        let mut state = both();
        merge(&mut state, "SID=gone; Path=/; Max-Age=0");
        assert_eq!(values(&state), ["wide"]);

        let mut state = both();
        merge(
            &mut state,
            "SID=gone; Domain=.notebook.google.com; Path=/; Max-Age=0",
        );
        assert_eq!(values(&state), ["host"]);
    }
}
