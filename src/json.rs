//! Read response items and continuation paths.

// Use the JSON value type exposed by Laravel.
use serde_json::Value;

/// Extract a page's items while preserving the difference between arrays and objects.
pub(crate) fn items(document: &Value, path: &str) -> Option<Vec<Value>> {
    // Split the item path into keys.
    let segments: Vec<_> = path.split('.').collect();

    // Require an array using the original JSON container types.
    let Value::Array(items) = data_get(document, &segments, false)? else {
        return None;
    };

    // Ordinary paths select the same values in both decoding modes.
    if !segments.contains(&"*") {
        return Some(items);
    }

    // Read wildcard items with associative object traversal enabled.
    match data_get(document, &segments, true)? {
        Value::Array(items) => Some(items),
        _ => None,
    }
}

/// Extract continuation metadata using the ordinary JSON dot-notation path.
pub(crate) fn metadata(document: &Value, path: &str) -> Option<Value> {
    // Read associative continuation values.
    data_get(document, &path.split('.').collect::<Vec<_>>(), true)
}

/// Read object properties and array positions using dot notation.
fn data_get(value: &Value, segments: &[&str], associative: bool) -> Option<Value> {
    // Return the selected value at the end of the path.
    let Some((&segment, remaining)) = segments.split_first() else {
        return Some(value.clone());
    };

    // Apply wildcard paths to the values of an iterable JSON container.
    if segment == "*" {
        // Resolve each member and retain missing values as null.
        let select = |item| data_get(item, remaining, associative).unwrap_or(Value::Null);
        let selected: Vec<_> = match value {
            Value::Array(items) => items.iter().map(select).collect(),
            Value::Object(items) if associative => items.values().map(select).collect(),
            _ => return None,
        };

        // Flatten nested wildcard arrays.
        if remaining.contains(&"*") {
            return Some(Value::Array(
                selected
                    .into_iter()
                    .filter_map(|item| match item {
                        Value::Array(items) => Some(items),
                        _ => None,
                    })
                    .flatten()
                    .collect(),
            ));
        }

        // Preserve single wildcard values.
        return Some(Value::Array(selected));
    }

    // Handle positional and escaped selectors.
    let next = match (segment, value) {
        ("{first}", Value::Array(items)) => items.first(),
        ("{last}", Value::Array(items)) => items.last(),
        ("{first}", Value::Object(items)) => items.values().next(),
        ("{last}", Value::Object(items)) => items.values().next_back(),
        (r"\*", Value::Object(items)) => items.get("*"),
        (r"\{first}", Value::Object(items)) => items.get("{first}"),
        (r"\{last}", Value::Object(items)) => items.get("{last}"),
        (segment, Value::Object(items)) => items.get(segment),
        (segment, Value::Array(items)) => {
            // Require canonical non-negative indices.
            let index = segment.parse::<usize>().ok()?;
            if index.to_string() != segment {
                return None;
            }

            // Retrieve the indexed element.
            items.get(index)
        }
        _ => None,
    }?;

    // Continue through the remaining keys.
    data_get(next, remaining, associative)
}

// Verify the internal parser and helpers.
#[cfg(test)]
mod tests {
    // Import the functions under test.
    use super::*;
    use serde_json::json;

    /// Confirm dot notation can traverse objects, arrays, and wildcard paths.
    #[test]
    fn dot_notation_preserves_item_types_and_order() {
        // Build nested arrays and literal selector keys.
        let document = json!({
            "groups": [{"items": [1, 2]}, {"items": [3]}],
            "*": [4],
            "nested": {"z": [5], "a": [6]},
            "invalid": {"0": 1}
        });

        // Verify indexed, wildcard, and positional paths retain the expected item order.
        assert_eq!(
            items(&document, "groups.0.items"),
            Some(vec![json!(1), json!(2)])
        );
        assert_eq!(
            items(&document, "groups.*.items.*"),
            Some(vec![json!(1), json!(2), json!(3)])
        );
        assert_eq!(
            items(&document, "groups.{last}.items"),
            Some(vec![json!(3)])
        );
        assert_eq!(items(&document, "nested.{first}"), Some(vec![json!(5)]));
        assert_eq!(items(&document, r"\*"), Some(vec![json!(4)]));

        // Read associative values after validating nested wildcard paths.
        let named = json!({"groups":[{"members":{"a":{"id":1},"b":{"id":2}}}]});
        assert_eq!(
            items(&named, "groups.*.members.*.id"),
            Some(vec![json!(1), json!(2)])
        );

        // Reject object item structures while allowing scalar continuation metadata.
        assert_eq!(items(&document, "invalid"), None);
        assert_eq!(items(&document, "nested.*"), None);
        assert_eq!(metadata(&document, "groups.1.items.0"), Some(json!(3)));
    }
}
