//! Validate per-request pagination settings.

// Import validation and query helpers.
use crate::{Error, Result, is_blank, query};

/// Select pagination settings for an individual request.
///
/// Omit `page`, `cursor`, and `next` to use numbered pages starting at one.
/// Each setting can be supplied as a named field or through its builder method.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaginationOptions {
    /// The incrementing page parameter, defaulting to `page` when no strategy is selected.
    pub page: Option<String>,
    /// The JSON path containing the next cursor, sent as the `cursor` query parameter.
    pub cursor: Option<String>,
    /// The JSON next-link path, or `header` for HTTP Link headers.
    pub next: Option<String>,
    /// The JSON path containing an array of items, defaulting to `data`.
    pub items: String,
    /// The maximum number of pages to fetch, or `None` for no limit.
    pub limit: Option<i64>,
    /// Raw query defaults for every page.
    pub query: String,
}

// Supply default pagination settings.
impl Default for PaginationOptions {
    fn default() -> Self {
        // Use the default item path and strategy.
        Self {
            page: None,
            cursor: None,
            next: None,
            items: "data".to_owned(),
            limit: None,
            query: String::new(),
        }
    }
}

// Configure and validate request options.
impl PaginationOptions {
    /// Select the API's own incrementing page parameter.
    pub fn page(mut self, name: impl Into<String>) -> Self {
        // Capture the page parameter.
        self.page = Some(name.into());
        self
    }

    /// Select the JSON path containing the next cursor.
    pub fn cursor(mut self, path: impl Into<String>) -> Self {
        // Capture the cursor path.
        self.cursor = Some(path.into());
        self
    }

    /// Select the JSON next-link path or the reserved `header` strategy.
    pub fn next(mut self, path: impl Into<String>) -> Self {
        // Capture the next-link selector.
        self.next = Some(path.into());
        self
    }

    /// Select the JSON path containing the page's item array.
    pub fn items(mut self, path: impl Into<String>) -> Self {
        // Override the default item path.
        self.items = path.into();
        self
    }

    /// Limit the number of pages consumed during each traversal.
    pub fn limit(mut self, pages: i64) -> Self {
        // Capture the limit for validation.
        self.limit = Some(pages);
        self
    }

    /// Capture a raw query string whose values act as defaults on every page.
    pub fn query(mut self, query: impl Into<String>) -> Self {
        // Preserve the raw query.
        self.query = query.into();
        self
    }

    /// Capture default query parameters while preserving their order and repeated names.
    ///
    /// Values supplied here are encoded according to RFC 3986. Values already
    /// present in a page URL take precedence over these defaults.
    pub fn query_parameters<K, V>(mut self, parameters: impl IntoIterator<Item = (K, V)>) -> Self
    where
        K: AsRef<str>,
        V: ToString,
    {
        // Encode query defaults once.
        self.query = query::encode_parameters(parameters);
        self
    }

    /// Validate pagination settings before returning a lazy collection.
    pub(crate) fn validate(self) -> Result<Settings> {
        // Reject conflicting strategies.
        if [&self.page, &self.cursor, &self.next]
            .into_iter()
            .filter(|value| value.is_some())
            .count()
            > 1
        {
            return Err(Error::argument(
                "HTTP paginate accepts only one of page, cursor, or next.",
            ));
        }

        // Reject blank names and paths.
        for (name, value) in [
            ("page", self.page.as_deref()),
            ("cursor", self.cursor.as_deref()),
            ("next", self.next.as_deref()),
            ("items", Some(self.items.as_str())),
        ] {
            if value.is_some_and(is_blank) {
                return Err(Error::argument(format!(
                    "The HTTP paginate {name} must not be empty."
                )));
            }
        }

        // Require a positive page limit.
        if self.limit.is_some_and(|limit| limit <= 0) {
            return Err(Error::argument(
                "The HTTP paginate limit must be a positive number of pages.",
            ));
        }

        // Select the validated strategy.
        let strategy = if let Some(path) = self.cursor {
            Strategy::Cursor(path)
        } else if let Some(path) = self.next {
            // Reserve header for HTTP Link parsing.
            if path == "header" {
                Strategy::Link
            } else {
                Strategy::Next(path)
            }
        } else {
            // Default to numbered pages.
            Strategy::Page(self.page.unwrap_or_else(|| "page".to_owned()))
        };

        // Capture the validated settings.
        Ok(Settings {
            strategy,
            items: self.items,
            limit: self.limit.map(|limit| limit as u64),
            query: self.query,
        })
    }
}

/// Retain the validated settings for every independent traversal.
#[derive(Clone, Debug)]
pub(crate) struct Settings {
    /// The selected continuation strategy after validating the caller's options.
    pub strategy: Strategy,
    /// The JSON path containing each page's item array.
    pub items: String,
    /// The validated positive page limit, or no limit for unrestricted traversal.
    pub limit: Option<u64>,
    /// The default query string used when preparing page URLs.
    pub query: String,
}

/// Represent the single continuation strategy selected by the caller.
#[derive(Clone, Debug)]
pub(crate) enum Strategy {
    /// Increment the selected page query parameter from one.
    Page(String),
    /// Read the next token from the response's JSON metadata.
    Cursor(String),
    /// Follow the next URL supplied at the selected JSON path.
    Next(String),
    /// Follow the first applicable next relation in the HTTP Link headers.
    Link,
}
