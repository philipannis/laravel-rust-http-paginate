//! Merge query defaults and replace pagination values.

// Import the query encoding and validation helpers.
use std::collections::HashSet;

// Import URI and percent-encoding types.
use percent_encoding::{
    AsciiSet, NON_ALPHANUMERIC, percent_decode, percent_decode_str, utf8_percent_encode,
};
use url::Url;

// Import pagination error types.
use crate::{Error, Result};

/// Encode structured query defaults using the same unreserved characters as RFC 3986.
pub(crate) fn encode_parameters<K, V>(parameters: impl IntoIterator<Item = (K, V)>) -> String
where
    K: AsRef<str>,
    V: ToString,
{
    // Keep unreserved RFC 3986 characters.
    const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~');

    // Encode ordered names and values.
    parameters
        .into_iter()
        .map(|(name, value)| {
            // Encode the name and value separately.
            format!(
                "{}={}",
                utf8_percent_encode(name.as_ref(), UNRESERVED),
                utf8_percent_encode(&value.to_string(), UNRESERVED),
            )
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// Merge query defaults with URL-specific values.
pub(crate) fn with_defaults(url: &mut Url, defaults: &str) {
    // Preserve repeated values and dotted names.
    let query = encode_query(url.query().unwrap_or_default(), true);
    let defaults = encode_query(defaults, true);

    // Match the decoded names used by the URI query filter.
    let names: HashSet<Vec<u8>> = pairs(&query)
        .map(|part| percent_decode(&form_name(part)).collect())
        .collect();

    // Remove overlapping defaults without re-encoding their values.
    let query = pairs(&defaults)
        .filter(|part| !names.contains(&raw_name(part)))
        .chain(pairs(&query))
        .collect::<Vec<_>>()
        .join("&");

    // Replace the merged query.
    url.set_query((!query.is_empty()).then_some(query.as_str()));
}

/// Replace one query parameter without re-serializing unrelated values.
pub(crate) fn replace_value(url: &mut Url, name: &str, value: &str) {
    // Encode the replacement pair.
    let decoded_name = percent_decode_str(name).collect::<Vec<_>>();
    let replacement = format!(
        "{}={}",
        encode_query(name, false),
        encode_query(value, false)
    );

    // Remove all matching query names.
    let query = pairs(url.query().unwrap_or_default())
        .filter(|part| raw_name(part) != decoded_name)
        .chain(std::iter::once(replacement.as_str()))
        .collect::<Vec<_>>()
        .join("&");

    // Preserve unrelated values.
    url.set_query(Some(&query));
}

/// Remove the query suffix that Laravel appends to its resolved URL.
pub(crate) fn remove_native_suffix(url: &mut Url, native: &str) -> Result<()> {
    // Keep the URL when there are no native defaults.
    if native.is_empty() {
        return Ok(());
    }

    // Keep the endpoint query.
    let full = url.query().unwrap_or_default();
    let original = if full == native {
        None
    } else {
        Some(
            full.strip_suffix(&format!("&{native}"))
                .ok_or_else(|| {
                    Error::argument(
                        "HTTP paginate could not read Laravel's configured query parameters.",
                    )
                })?
                .to_owned(),
        )
    };
    url.set_query(original.as_deref());
    Ok(())
}

/// Avoid duplicating query parameters that Laravel will append itself.
pub(crate) fn without_native_duplicates(url: &Url, native: &str) -> Result<Url> {
    // Use the original URL when there are no native defaults.
    let mut endpoint = url.clone();
    if native.is_empty() {
        return Ok(endpoint);
    }

    // Compare overlapping native query values.
    let original = url.query().unwrap_or_default();
    let names: HashSet<_> = pairs(native).map(form_name).collect();
    for name in &names {
        // Compare decoded values while preserving their order.
        let actual = values(original, name);
        let expected = values(native, name);

        // Laravel exposes no way to replace an appended query value.
        if !actual.is_empty() && actual != expected {
            return Err(Error::argument(
                "HTTP paginate cannot override Laravel query parameters. Use PaginationOptions::query() for overridable defaults.",
            ));
        }
    }

    // Let Laravel append matching native values exactly once.
    let query = pairs(original)
        .filter(|part| !names.contains(&form_name(part)))
        .collect::<Vec<_>>()
        .join("&");
    endpoint.set_query((!query.is_empty()).then_some(query.as_str()));
    Ok(endpoint)
}

/// Read the ordered decoded values for one query name.
fn values(query: &str, name: &[u8]) -> Vec<Vec<u8>> {
    // Preserve repeated values and normalize their form escapes.
    pairs(query)
        .filter(|part| form_name(part) == name)
        .map(|part| {
            // Decode the value after the first separator.
            let value = part.split_once('=').map_or("", |(_, value)| value);
            percent_decode_str(&value.replace('+', " ")).collect()
        })
        .collect()
}

/// Read the unique initial cursor for cycle detection.
pub(crate) fn initial_cursor(url: &Url) -> Option<String> {
    // Decode the initial cursor values.
    let mut cursors = url
        .query_pairs()
        .filter(|(name, _)| name == "cursor")
        .map(|(_, value)| value.into_owned());

    // Require a single initial cursor.
    let first = cursors.next()?;
    cursors.next().is_none().then_some(first)
}

/// Keep empty fields within a non-empty raw query string.
fn pairs(query: &str) -> impl Iterator<Item = &str> {
    // Split non-empty queries into pairs.
    query.split('&').filter(move |_| !query.is_empty())
}

/// Extract a pair's name without decoding its value.
fn pair_name(part: &str) -> &str {
    // Split at the first equals sign.
    part.split_once('=').map_or(part, |(name, _)| name)
}

/// Decode a name without interpreting a plus sign as a space.
fn raw_name(part: &str) -> Vec<u8> {
    // Match the URI library's raw name comparison.
    percent_decode_str(pair_name(part)).collect()
}

/// Compare query defaults using the usual form-encoded parameter names.
fn form_name(part: &str) -> Vec<u8> {
    // Decode form-encoded names.
    percent_decode_str(&pair_name(part).replace('+', " ")).collect()
}

/// Encode query values and preserve valid escapes.
fn encode_query(value: &str, separators: bool) -> String {
    // Use uppercase hexadecimal escapes.
    const HEX: &[u8] = b"0123456789ABCDEF";
    let bytes = value.as_bytes();
    let mut encoded = String::with_capacity(value.len());

    // Inspect each query byte.
    for (index, byte) in bytes.iter().copied().enumerate() {
        // Retain allowed URI query characters.
        let allowed = byte.is_ascii_alphanumeric() || b"-._~!$'()*,;:@/?".contains(&byte);
        let escape = byte == b'%'
            && bytes
                .get(index + 1..index + 3)
                .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit));

        // Retain allowed characters and escapes.
        if allowed || escape || (separators && b"=&+".contains(&byte)) {
            encoded.push(char::from(byte));
        } else {
            // Encode other characters.
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }

    // Return the encoded query.
    encoded
}

// Verify the internal parser and helpers.
#[cfg(test)]
mod tests {
    // Import the functions under test.
    use super::*;

    /// Confirm raw and structured defaults share the same precedence rules.
    #[test]
    fn defaults_preserve_query_spelling_and_repeated_values() {
        // Supply URL overrides, repeated filters, and a default flag without a value.
        let mut url =
            Url::parse("https://api.example.test/users?filter%2Ename=Ada%20Lovelace&tag=a&tag=b")
                .unwrap();
        with_defaults(&mut url, "tenant=42&filter.name=old&tag=old&flag");

        // Retain raw values and non-conflicting defaults.
        assert_eq!(
            url.query(),
            Some("tenant=42&flag&filter%2Ename=Ada%20Lovelace&tag=a&tag=b")
        );

        // Confirm RFC 3986 encoding.
        assert_eq!(
            encode_parameters([("filter.name", "Ada Lovelace"), ("tag", "+/%")]),
            "filter.name=Ada%20Lovelace&tag=%2B%2F%25"
        );
    }

    /// Confirm query merging matches decoded and raw name comparisons.
    #[test]
    fn defaults_match_uri_query_filtering() {
        // Preserve literal plus signs and double-encoded query names.
        let mut url = Url::parse(
            "https://api.example.test/users?filter+name=url&literal%2Bkey=url&encoded%2520name=url",
        )
        .unwrap();
        with_defaults(
            &mut url,
            "filter+name=default&literal%2Bkey=default&encoded%2520name=default",
        );

        // Match the original URI library's filtering behavior.
        assert_eq!(
            url.query(),
            Some(
                "filter+name=default&encoded%2520name=default&filter+name=url&literal%2Bkey=url&encoded%2520name=url"
            )
        );
    }

    /// Confirm encoded parameter names and reserved cursor characters survive replacement.
    #[test]
    fn pagination_replaces_all_previous_values() {
        // Supply duplicate names and a reserved-character token.
        let mut url =
            Url::parse("https://api.example.test/users?cursor=old&tag=a&cu%72sor=older").unwrap();
        replace_value(&mut url, "cursor", "a+b/==&c%20d#e%");

        // Retain the tag and encoded cursor.
        assert_eq!(
            url.query(),
            Some("tag=a&cursor=a%2Bb/%3D%3D%26c%20d%23e%25")
        );
    }
}
