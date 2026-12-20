//! Parse next relations in HTTP Link headers.

// Import the HTTP header and parsing types.
use std::sync::LazyLock;

// Import header and parser dependencies.
use http::header::{HeaderMap, LINK};
use percent_encoding::{CONTROLS, percent_encode};
use regex::bytes::Regex;

/// Parse URI references with quoted and escaped delimiters.
static LINKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?-u)<([^>]*)>((?:[^",]|"(?:[^"\\]|\\.)*")*)"#).expect("valid Link pattern")
});

/// Read a parameter's name and its quoted or unquoted value.
static PARAMETERS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?-u);\s*([^\s=;]+)\s*=\s*("(?:[^"\\]|\\.)*"|[^\s;,]+)"#)
        .expect("valid Link parameter pattern")
});

/// Remove quoted-string escaping before interpreting a relation list.
static ESCAPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?-u)\\(.)").expect("valid quoted-string escape pattern"));

/// Find the first applicable next relation across all HTTP Link header fields.
pub(crate) fn next(headers: &HeaderMap) -> Option<String> {
    // Inspect separate Link fields in the order supplied by the API.
    for header in headers.get_all(LINK) {
        // Preserve URI and quoted commas.
        for link in LINKS.captures_iter(header.as_bytes()) {
            // Track the first relation and anchor.
            let mut relation = None;
            let mut anchored = false;

            // Parse quoted and unquoted attributes.
            for parameter in PARAMETERS.captures_iter(&link[2]) {
                let name = &parameter[1];

                // An explicit anchor changes the link's context.
                if name.eq_ignore_ascii_case(b"anchor") {
                    anchored = true;
                    break;
                }

                // Use the first relation per RFC 8288.
                if name.eq_ignore_ascii_case(b"rel") && relation.is_none() {
                    // Unescape the relation value.
                    let value = &parameter[2];
                    relation = Some(
                        if value.starts_with(b"\"") && value.ends_with(b"\"") && value.len() >= 2 {
                            ESCAPE
                                .replace_all(&value[1..value.len() - 1], &b"$1"[..])
                                .into_owned()
                        } else {
                            value.to_owned()
                        },
                    );
                }
            }

            // Match complete next relation tokens.
            if !anchored
                && relation.is_some_and(|value| {
                    value
                        .split(u8::is_ascii_whitespace)
                        .any(|token| token.eq_ignore_ascii_case(b"next"))
                })
            {
                // Encode non-UTF-8 target bytes.
                return Some(match std::str::from_utf8(&link[1]) {
                    Ok(target) => target.to_owned(),
                    Err(_) => percent_encode(&link[1], CONTROLS).to_string(),
                });
            }
        }
    }

    // End when no next relation exists.
    None
}

// Verify the internal parser and helpers.
#[cfg(test)]
mod tests {
    // Import the functions under test.
    use http::header::HeaderValue;

    // Import the Link parser.
    use super::*;

    /// Confirm relation parsing preserves URI and quoted-string punctuation.
    #[test]
    fn next_relation_is_parsed() {
        // Supply Link fields and expected next references.
        let cases: &[(&[&str], Option<&str>)] = &[
            // Accept absolute references and quoted or unquoted relation forms.
            (
                &[r#"<https://api.example.test/users?page=2>; rel="next""#],
                Some("https://api.example.test/users?page=2"),
            ),
            (&["<?page=2>; rel=next"], Some("?page=2")),
            (
                &[r#"<?page=1>; rel="prev", <?page=2>; rel="next", <?page=9>; rel="last""#],
                Some("?page=2"),
            ),
            (
                &[r#"<?page=1>; rel="prev""#, r#"<?page=2>; rel="next""#],
                Some("?page=2"),
            ),
            (&[r#"<?page=2>; rel="alternate next""#], Some("?page=2")),
            (&[r#"<?page=2>; REL="NEXT""#], Some("?page=2")),
            (&["<?page=2>;\t rel = \"next\""], Some("?page=2")),
            // Preserve escaped and quoted delimiters.
            (&[r#"<?cursor=a,b>; rel="next""#], Some("?cursor=a,b")),
            (&[r#"<?cursor=a;b>; rel="next""#], Some("?cursor=a;b")),
            (
                &[r#"<?page=2>; title="Two, three"; rel="next""#],
                Some("?page=2"),
            ),
            (
                &[r#"<?page=2>; title="Two; three"; rel="next""#],
                Some("?page=2"),
            ),
            (
                &[r#"<?page=2>; title="Two \"quoted\" pages, next"; rel="next""#],
                Some("?page=2"),
            ),
            (&[r#"<?page=2>; rel="alternate ne\xt""#], Some("?page=2")),
            // Ignore duplicates, anchors, and unrelated relations.
            (&[r#"<?page=2>; title="; rel=next"; rel="prev""#], None),
            (&[r#"<?page=2>; rel="prev"; rel="next""#], None),
            (&[r#"<?page=2>; rel="next"; anchor="/other""#], None),
            (
                &[r#"<?page=2>; anchor="/other"; rel="next", <?page=3>; rel="next""#],
                Some("?page=3"),
            ),
            (&[r#"<?page=2>; rel="next-page""#], None),
            (&[r#"<?page=2>; title="next""#], None),
            (&[""], None),
            (&[], None),
        ];

        // Exercise each header form.
        for (fields, expected) in cases {
            // Preserve repeated fields in their supplied order.
            let mut headers = HeaderMap::new();
            for field in *fields {
                headers.append(LINK, HeaderValue::from_str(field).unwrap());
            }

            // Compare the parsed URI reference.
            assert_eq!(next(&headers).as_deref(), *expected, "fields: {fields:?}");
        }
    }

    /// Confirm opaque quoted bytes preserve next relations.
    #[test]
    fn quoted_header_octets_are_preserved() {
        // Retain a quoted title containing an opaque non-UTF-8 byte.
        let mut headers = HeaderMap::new();
        headers.append(
            LINK,
            HeaderValue::from_bytes(b"<?page=2>; title=\"\xff\"; rel=next").unwrap(),
        );

        // Preserve the adjacent next relation.
        assert_eq!(next(&headers).as_deref(), Some("?page=2"));
    }
}
