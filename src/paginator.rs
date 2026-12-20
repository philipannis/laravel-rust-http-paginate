//! Traverse an API one page at a time.

// Import the stream, client, and pagination types.
use std::collections::HashSet;
use std::pin::Pin;

// Import the native stream and HTTP client types.
use futures_core::Stream;
use laravel::http::client::{PendingRequest, Response};
use serde_json::Value;
use url::Url;

// Import pagination settings and helpers.
use crate::options::{Settings, Strategy};
use crate::{Error, Result, is_blank, json, link, query};

/// A lazy stream of individual API items and terminal errors.
pub type PaginationStream = Pin<Box<dyn Stream<Item = Result<Value>> + Send>>;

/// A reusable lazy collection of ordered API items.
#[derive(Clone)]
#[must_use = "pagination sends requests when its stream is consumed"]
pub struct LazyCollection {
    /// The original configured Laravel request.
    request: PendingRequest,
    /// The expanded initial endpoint.
    url: Url,
    /// Query parameters retained by Laravel's builder.
    native_query: String,
    /// The validated pagination settings.
    settings: Settings,
}

// Construct and consume the lazy collection.
impl LazyCollection {
    /// Validate and capture an independent request snapshot.
    pub(crate) fn new(request: PendingRequest, settings: Settings) -> Result<Self> {
        // Require the GET verb used for pagination.
        if request.method() != http::Method::GET {
            return Err(Error::argument("HTTP paginate requires a GET request."));
        }

        // Resolve the initial endpoint using Laravel's URL handling.
        let mut url = request.url()?;

        // Read the builder's appended query without making a request.
        let probe = request.get("https://pagination.invalid/").url()?;
        let native_query = probe.query().unwrap_or_default().to_owned();
        query::remove_native_suffix(&mut url, &native_query)?;

        // Capture the settings and defer every network operation.
        Ok(Self {
            request,
            url,
            native_query,
            settings,
        })
    }

    /// Start an independent stream without sending any requests.
    pub fn iter(&self) -> PaginationStream {
        // Clone the original request and settings for each traversal.
        let collection = self.clone();

        // Fetch pages as their items are needed.
        Box::pin(async_stream::try_stream! {
            // Initialize the traversal state.
            let mut url = collection.url;
            let settings = collection.settings;
            query::with_defaults(&mut url, &settings.query);
            let mut page = 1u64;
            let mut seen = HashSet::new();

            // Fetch one page at a time until traversal ends.
            loop {
                // Replace the numbered page parameter and remove fragments.
                if let Strategy::Page(name) = &settings.strategy {
                    query::replace_value(&mut url, name, &page.to_string());
                }
                url.set_fragment(None);

                // Merge Laravel's appended query values.
                let endpoint = query::without_native_duplicates(&url, &collection.native_query)?;
                let request = collection.request.get(endpoint.to_string());
                let requested_url = request.url()?;

                // Seed cursor history from the initial request.
                if page == 1
                    && matches!(settings.strategy, Strategy::Cursor(_))
                    && let Some(cursor) = query::initial_cursor(&requested_url)
                {
                    seen.insert(cursor);
                }

                // Reject a repeated URL before fetching another page.
                if matches!(settings.strategy, Strategy::Next(_) | Strategy::Link)
                    && !seen.insert(requested_url.to_string())
                {
                    Err(Error::RepeatedNextUrl)?;
                }

                // Send through Laravel with its original options and hooks.
                let response = request.send().await?;
                let document = response_document(&response)?;
                let items = json::items(&document, &settings.items)
                    .ok_or_else(|| Error::InvalidItems(settings.items.clone()))?;
                let empty = items.is_empty();

                // Yield every item before inspecting continuation metadata.
                for item in items {
                    yield item;
                }

                // Finish at the limit or the first empty numbered page.
                if settings.limit.is_some_and(|limit| page >= limit)
                    || (empty && matches!(settings.strategy, Strategy::Page(_)))
                {
                    break;
                }

                // Advance using the selected pagination strategy.
                match &settings.strategy {
                    // The page counter supplies the next numbered value.
                    Strategy::Page(_) => {},
                    Strategy::Cursor(path) => {
                        // Missing, null, and blank cursors end traversal.
                        let cursor = match json::metadata(&document, path) {
                            None | Some(Value::Null) => break,
                            Some(Value::String(cursor)) if is_blank(&cursor) => break,
                            Some(Value::String(cursor)) => cursor,
                            Some(Value::Number(cursor)) if cursor.is_i64() => cursor.to_string(),
                            _ => Err(Error::InvalidCursor)?,
                        };

                        // Reject repeated cursors and replace the previous token.
                        if !seen.insert(cursor.clone()) {
                            Err(Error::RepeatedCursor)?;
                        }
                        query::replace_value(&mut url, "cursor", &cursor);
                    },
                    Strategy::Next(path) => {
                        // Read a JSON next URL and reject malformed values.
                        let next = match json::metadata(&document, path) {
                            None | Some(Value::Null) => break,
                            Some(Value::String(next)) if is_blank(&next) => break,
                            Some(Value::String(next)) => next,
                            _ => Err(Error::InvalidNextUrl)?,
                        };

                        // Resolve the link against the effective response URL.
                        url = follow_link(&response, &next, &settings.query)?;
                    },
                    Strategy::Link => {
                        // End when no applicable next relation remains.
                        let Some(next) = link::next(response.headers()) else { break; };
                        if is_blank(&next) {
                            break;
                        }

                        // Apply the same resolution used for JSON links.
                        url = follow_link(&response, &next, &settings.query)?;
                    },
                }

                // Count pages separately from retries.
                page += 1;
            }
        })
    }
}

// Describe the captured pagination settings.
impl std::fmt::Debug for LazyCollection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Describe pagination settings safely.
        formatter
            .debug_struct("LazyCollection")
            .field("strategy", &self.settings.strategy)
            .field("items", &self.settings.items)
            .field("limit", &self.settings.limit)
            .finish_non_exhaustive()
    }
}

/// Validate a response and decode its JSON document.
fn response_document(response: &Response) -> Result<Value> {
    // Preserve Laravel's status error and original response.
    if !response.successful() {
        response.clone().ensure_successful()?;
    }

    // Decode the body without conflating JSON objects and arrays.
    serde_json::from_slice(response.bytes()).map_err(Error::InvalidJson)
}

/// Resolve a next link and merge its query defaults.
fn follow_link(response: &Response, next: &str, defaults: &str) -> Result<Url> {
    // Use the effective response URL after redirects.
    let mut url = Url::parse(response.url())?.join(next)?;

    // Require an HTTP endpoint before Laravel resolves the request.
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::argument(
            "The HTTP paginate next URL must use HTTP or HTTPS.",
        ));
    }

    // Merge the configured defaults into the resolved query.
    query::with_defaults(&mut url, defaults);

    // Return the next endpoint for traversal.
    Ok(url)
}
