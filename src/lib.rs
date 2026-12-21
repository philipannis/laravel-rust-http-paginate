//! Laravel HTTP Paginate adds lazy pagination to Laravel's HTTP client.
//!
//! Select numbered pages, cursors, JSON next links, or HTTP Link headers.
//!
//! ```no_run
//! use laravel::stream::TryStreamExt;
//! use laravel::http::client;
//! use laravel_http_paginate::{Paginate, PaginationOptions};
//!
//! # async fn example(token: &str) -> laravel::Result<()> {
//! // Configure the request before capturing pagination settings.
//! let products = client::get("https://api.example.com/products")
//!     .token(token)
//!     .accept_json()
//!     .paginate(PaginationOptions::default().cursor("meta.next_cursor"))?;
//!
//! // Fetch pages as their individual products are consumed.
//! let mut items = products.iter();
//! while let Some(product) = items.try_next().await? {
//!     println!("{product}");
//! }
//! # Ok(())
//! # }
//! ```

// Keep pagination internals private.
mod error;
mod json;
mod link;
mod options;
mod paginator;
mod query;

// Expose the public pagination API.
pub use error::{Error, Result};
pub use options::PaginationOptions;
pub use paginator::{LazyCollection, PaginationStream};

// Use Laravel's native client and request builder.
use laravel::http::client::{Client, PendingRequest};

/// Add pagination to Laravel's configured HTTP request builder.
pub trait Paginate {
    /// Capture a GET request for lazy pagination.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid endpoints or pagination settings.
    fn paginate(&self, options: PaginationOptions) -> Result<LazyCollection>;
}

// Extend the configured request builder.
impl Paginate for PendingRequest {
    fn paginate(&self, options: PaginationOptions) -> Result<LazyCollection> {
        // Validate settings and snapshot the original request.
        LazyCollection::new(self.clone(), options.validate()?)
    }
}

/// Add pagination directly to a configured Laravel HTTP client.
pub trait PaginateClient {
    /// Capture a GET endpoint for lazy pagination.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid endpoints or pagination settings.
    fn paginate(
        &self,
        url: impl Into<String>,
        options: PaginationOptions,
    ) -> Result<LazyCollection>;
}

// Extend the configured HTTP client.
impl PaginateClient for Client {
    fn paginate(
        &self,
        url: impl Into<String>,
        options: PaginationOptions,
    ) -> Result<LazyCollection> {
        // Start the request through the caller's client.
        self.get(url).paginate(options)
    }
}

/// Recognize blank settings and continuation values.
fn is_blank(value: &str) -> bool {
    // Match PHP's default whitespace and control characters.
    value
        .trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b'])
        .is_empty()
}
