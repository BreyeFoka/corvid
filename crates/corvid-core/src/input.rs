//! Turns what someone typed into the address box into a URL to load.

/// Where searches go until search engines are configurable.
pub const SEARCH_URL: &str = "https://duckduckgo.com/?q=";
pub const HOME_URL: &str = "https://duckduckgo.com/";

/// A URL as-is, a bare host like `github.com/foo` with `https://` added,
/// or anything else as a web search.
pub fn to_url(input: &str) -> String {
    let text = input.trim();
    if text.is_empty() {
        return HOME_URL.to_string();
    }
    if has_scheme(text) {
        return text.to_string();
    }
    if let Some(host) = host_part(text) {
        let scheme = if is_local(host) { "http" } else { "https" };
        return format!("{scheme}://{text}");
    }
    format!("{SEARCH_URL}{}", encode_query(text))
}

fn has_scheme(text: &str) -> bool {
    const SCHEMES: [&str; 7] = [
        "http://",
        "https://",
        "file://",
        "about:",
        "data:",
        "chrome://",
        "view-source:",
    ];
    let lower = text.to_ascii_lowercase();
    SCHEMES.iter().any(|scheme| lower.starts_with(scheme))
}

/// The host of `text` if it looks like an address rather than a search.
fn host_part(text: &str) -> Option<&str> {
    if text.contains(char::is_whitespace) {
        return None;
    }
    let authority = text.split(['/', '?', '#']).next().unwrap_or_default();
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => authority,
    };
    let dotted = host.contains('.') && !host.starts_with('.') && !host.ends_with('.');
    (host == "localhost" || dotted).then_some(host)
}

fn is_local(host: &str) -> bool {
    host == "localhost" || host.starts_with("127.") || host.ends_with(".localhost")
}

fn encode_query(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_full_urls() {
        assert_eq!(to_url("https://example.com/a"), "https://example.com/a");
        assert_eq!(to_url("  about:blank "), "about:blank");
        assert_eq!(to_url("HTTP://Example.com"), "HTTP://Example.com");
    }

    #[test]
    fn adds_https_to_bare_hosts() {
        assert_eq!(to_url("github.com"), "https://github.com");
        assert_eq!(to_url("github.com/BreyeFoka?tab=repos"), "https://github.com/BreyeFoka?tab=repos");
    }

    #[test]
    fn uses_http_for_local_hosts() {
        assert_eq!(to_url("localhost:3000"), "http://localhost:3000");
        assert_eq!(to_url("127.0.0.1:8080/x"), "http://127.0.0.1:8080/x");
    }

    #[test]
    fn searches_everything_else() {
        assert_eq!(to_url("rust cef"), "https://duckduckgo.com/?q=rust+cef");
        assert_eq!(to_url("c++"), "https://duckduckgo.com/?q=c%2B%2B");
        assert_eq!(to_url("e.g. this"), "https://duckduckgo.com/?q=e.g.+this");
        assert_eq!(to_url(".hidden"), "https://duckduckgo.com/?q=.hidden");
    }

    #[test]
    fn empty_input_goes_home() {
        assert_eq!(to_url("   "), HOME_URL);
    }
}
