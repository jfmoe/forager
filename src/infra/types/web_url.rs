//! The check a URL a command fetches or maps passes before any request.

/// Says why `url` cannot be requested, or `None` when it is an http(s) URL with a host.
#[must_use]
pub(crate) fn web_url_problem(url: &str) -> Option<String> {
    match reqwest::Url::parse(url) {
        Err(error) => Some(format!("`{url}` is not a URL: {error}")),
        Ok(parsed) if !matches!(parsed.scheme(), "http" | "https") => {
            Some(format!("`{url}` is not an http or https URL"))
        }
        Ok(parsed) if parsed.host_str().is_none_or(str::is_empty) => {
            Some(format!("`{url}` has no host"))
        }
        Ok(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::web_url_problem;

    #[test]
    fn only_an_http_or_https_url_with_a_host_can_be_requested() {
        let accepted = [
            "https://example.test/article?id=1",
            "http://localhost:8080/",
        ]
        .map(|url| web_url_problem(url).is_none());
        let refused = [
            "example.test/article",
            "ftp://example.test/file",
            "file:///etc/hosts",
            "https://",
            "mailto:someone@example.test",
            "",
        ]
        .map(|url| web_url_problem(url).is_some());

        assert_eq!((accepted, refused), ([true; 2], [true; 6]));
    }
}
