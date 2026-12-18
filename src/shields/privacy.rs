//! Removes tracking parameters from URLs (`utm_source`, `fbclid`, `gclid`, …).

use url::Url;

/// Query parameters that only serve to track clicks across sites.
const TRACKING_PARAMS: &[&str] = &[
    "fbclid",
    "gclid",
    "gclsrc",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "yclid",
    "twclid",
    "ttclid",
    "igshid",
    "igsh",
    "li_fat_id",
    "mc_cid",
    "mc_eid",
    "mkt_tok",
    "_hsenc",
    "_hsmi",
    "__hssc",
    "__hstc",
    "__hsfp",
    "hsCtaTracking",
    "oly_anon_id",
    "oly_enc_id",
    "rb_clickid",
    "s_cid",
    "vero_conv",
    "vero_id",
    "wickedid",
    "_openstat",
    "srsltid",
    "ref_src",
];

fn is_tracking_param(name: &str) -> bool {
    name.starts_with("utm_") || TRACKING_PARAMS.iter().any(|p| p.eq_ignore_ascii_case(name))
}

/// Returns `url` without its tracking parameters, or `None` if it has none.
pub fn strip_tracking_params(url: &str) -> Option<String> {
    let mut parsed = Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let pairs: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
    let kept: Vec<&(String, String)> = pairs
        .iter()
        .filter(|(k, _)| !is_tracking_param(k))
        .collect();
    if kept.len() == pairs.len() {
        return None;
    }
    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        parsed.query_pairs_mut().clear().extend_pairs(kept);
    }
    Some(parsed.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_tracking_params_and_keeps_the_rest() {
        assert_eq!(
            strip_tracking_params("https://example.com/a?id=4&utm_source=x&fbclid=abc#top")
                .as_deref(),
            Some("https://example.com/a?id=4#top")
        );
    }

    #[test]
    fn drops_empty_query() {
        assert_eq!(
            strip_tracking_params("https://shop.example/?gclid=1&utm_medium=cpc").as_deref(),
            Some("https://shop.example/")
        );
    }

    #[test]
    fn leaves_clean_urls_alone() {
        assert_eq!(strip_tracking_params("https://example.com/?q=rust"), None);
        assert_eq!(strip_tracking_params("about:blank"), None);
        assert_eq!(strip_tracking_params("not a url"), None);
    }
}
