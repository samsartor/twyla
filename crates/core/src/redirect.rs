//! Shared redirect target and status data types.

use ecow::{EcoString, eco_format};
use typst_library::diag::bail;
use typst_library::foundations::cast;
use url::{Position, Url};

/// A validated `document(redirect: ..)` target, in its one serialized form:
/// either an absolute URL with a scheme and host (`https://example.org/project`)
/// or a root-relative path (`/new-home/`), normalized and percent-encoded by
/// the WHATWG URL parser. The result is plain ASCII with no whitespace, so it
/// is safe as an HTTP header value and as one field of a `_redirects` line.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Redirect(pub EcoString);

/// A placeholder origin for normalizing root-relative targets and for
/// resolving URLs on a site with no `--base-url`.
pub const PLACEHOLDER_ORIGIN: &str = "http://twyla.invalid";

impl Redirect {
    /// Validate and normalize a target. See [`Redirect`].
    pub fn parse(raw: &str) -> Result<Self, EcoString> {
        if raw.is_empty() {
            return Err("redirect target must not be empty".into());
        }
        if raw.chars().any(char::is_whitespace) {
            return Err("redirect target must not contain whitespace".into());
        }
        if raw.chars().any(char::is_control) {
            return Err("redirect target must not contain control characters".into());
        }
        let shape = "redirect target must be an absolute URL with a scheme and host \
                     (`https://example.org/x`) or a root-relative path starting with `/` \
                     (`/x/`)";
        if raw.starts_with("//") {
            return Err(eco_format!(
                "{shape}; `{raw}` is protocol-relative, write the scheme"
            ));
        }
        if raw.starts_with('/') {
            let url = Url::parse(PLACEHOLDER_ORIGIN)
                .and_then(|base| base.join(raw))
                .map_err(|e| eco_format!("invalid redirect target `{raw}`: {e}"))?;
            return Ok(Self(url[Position::BeforePath..].into()));
        }
        match Url::parse(raw) {
            Ok(url) if url.has_host() && !url.cannot_be_a_base() => Ok(Self(url.as_str().into())),
            _ => Err(eco_format!("{shape}, not `{raw}`")),
        }
    }

    /// The target resolved against `base` (the page's own URL), for comparing
    /// it with a URL written in the page's HTML.
    pub fn resolve(&self, base: &Url) -> Option<Url> {
        base.join(&self.0).ok()
    }
}

cast! {
    Redirect,
    self => self.0.into_value(),
    v: EcoString => match Redirect::parse(&v) {
        Ok(redirect) => redirect,
        Err(msg) => bail!("{msg}"),
    },
}

/// A `document(redirect-status: ..)` value: one of the redirect codes
/// Cloudflare Pages accepts in `_redirects`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RedirectStatus(pub u16);

cast! {
    RedirectStatus,
    self => (self.0 as i64).into_value(),
    v: i64 => match v {
        301 | 302 | 307 | 308 => Self(v as u16),
        _ => bail!("redirect status must be 301, 302, 307, or 308"),
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_are_validated_and_normalized() {
        let ok = |s: &str| Redirect::parse(s).unwrap().0.to_string();
        assert_eq!(ok("/new/"), "/new/");
        assert_eq!(ok("/a/../b?x=1&y=2#f"), "/b?x=1&y=2#f");
        assert_eq!(ok("/café"), "/caf%C3%A9");
        assert_eq!(ok("https://Example.org"), "https://example.org/");
        assert_eq!(
            ok("https://example.org/a?b=c&d"),
            "https://example.org/a?b=c&d"
        );
        for bad in [
            "",
            "next",
            "../x",
            "//example.org/x",
            "mailto:a@b.c",
            "a b",
            "/a\tb",
        ] {
            assert!(Redirect::parse(bad).is_err(), "{bad:?} accepted");
        }
        assert!(
            Redirect::parse("/a\u{7f}b")
                .unwrap_err()
                .contains("control")
        );
    }
}
