//! Pure request-path classification: the first three rows of the decision table plus the
//! asset/route split the later rows depend on.

use std::borrow::Cow;

use percent_encoding::percent_decode_str;

/// What a percent-decoded request path is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PathClass<'a> {
    /// A segment starts with `.` (`/.env`, `/.git/config`). Never served.
    Hidden,
    /// A segment is `..`. Never served, however it would resolve.
    Traversal,
    /// Equal to an API prefix or under one (`/api`, `/api/`, `/api/x`; not `/apix`).
    Api,
    /// The last segment has an extension: a file that either exists or is a plain 404.
    Asset {
        /// The extension without the dot.
        ext: &'a str,
    },
    /// `/`, a directory path or a route without an extension: SPA fallback rules apply.
    Extensionless,
}

/// Percent-decode `path` (lossily for invalid UTF-8; the result is only ever compared and
/// classified, never used to open a file).
pub(crate) fn decode(path: &str) -> Cow<'_, str> {
    percent_decode_str(path).decode_utf8_lossy()
}

/// Classify an already percent-decoded path. `api_prefixes` must each start with `/`.
pub(crate) fn classify<'a>(path: &'a str, api_prefixes: &[String]) -> PathClass<'a> {
    let mut hidden = false;
    for segment in path.split('/') {
        if segment == ".." {
            return PathClass::Traversal;
        }
        if segment.starts_with('.') {
            hidden = true;
        }
    }
    if hidden {
        return PathClass::Hidden;
    }
    if api_prefixes.iter().any(|p| under_prefix(path, p)) {
        return PathClass::Api;
    }
    let last = path.rsplit('/').next().unwrap_or_default();
    match last.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() => PathClass::Asset { ext },
        _ => PathClass::Extensionless,
    }
}

/// `path` equals `prefix` or lies under it at a segment boundary. A trailing `/` on either side
/// is ignored, so `/api/` as a prefix matches `/api` and vice versa.
pub(crate) fn under_prefix(path: &str, prefix: &str) -> bool {
    let prefix = prefix.trim_end_matches('/');
    if prefix.is_empty() {
        return true;
    }
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefixes() -> Vec<String> {
        ["/api", "/graphql"].map(String::from).to_vec()
    }

    #[test]
    fn table() {
        let cases = [
            ("/", PathClass::Extensionless),
            ("/about", PathClass::Extensionless),
            ("/docs/", PathClass::Extensionless),
            ("/deep/client/route", PathClass::Extensionless),
            ("/apix", PathClass::Extensionless),
            ("/api", PathClass::Api),
            ("/api/", PathClass::Api),
            ("/api/x", PathClass::Api),
            ("/graphql", PathClass::Api),
            ("/assets/app.js", PathClass::Asset { ext: "js" }),
            ("/img/x.png", PathClass::Asset { ext: "png" }),
            ("/favicon.ico", PathClass::Asset { ext: "ico" }),
            ("/a.b/c", PathClass::Extensionless),
            ("/trailing.", PathClass::Extensionless),
            ("/.hidden", PathClass::Hidden),
            ("/.env", PathClass::Hidden),
            ("/.git/config", PathClass::Hidden),
            ("/a/./b", PathClass::Hidden),
            ("/a/../b", PathClass::Traversal),
            ("/../etc/passwd", PathClass::Traversal),
            ("/.hidden/../x", PathClass::Traversal),
            ("/api/../x", PathClass::Traversal),
        ];
        for (path, expected) in cases {
            assert_eq!(classify(path, &prefixes()), expected, "{path}");
        }
    }

    #[test]
    fn decoding_reveals_traversal() {
        let decoded = decode("/%2e%2e/index.html");
        assert_eq!(decoded, "/../index.html");
        assert_eq!(classify(&decoded, &prefixes()), PathClass::Traversal);
        assert_eq!(decode("/a%20b.js"), "/a b.js");
    }

    #[test]
    fn prefix_boundary() {
        assert!(under_prefix("/api", "/api/"));
        assert!(under_prefix("/api/", "/api"));
        assert!(under_prefix("/api/x", "/api"));
        assert!(!under_prefix("/apix", "/api"));
        assert!(!under_prefix("/ap", "/api"));
    }
}
