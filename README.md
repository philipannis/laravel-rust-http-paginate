# Laravel Rust HTTP Paginate

![Rust](https://img.shields.io/badge/Rust-1.99%2B-DEA584?style=flat-square)
![Laravel Rust](https://img.shields.io/badge/Laravel%20Rust-0.4-FF2D20?style=flat-square)
[![License](https://img.shields.io/badge/license-MIT-334155?style=flat-square)](LICENSE)

Add `paginate()` to Laravel for Rust's HTTP client to read paginated APIs through Laravel's asynchronous streams. Choose numbered pages, cursors, JSON next links, or HTTP Link headers using request options. Your existing authentication, headers, hooks, timeouts, and retries apply to every page.

Requests run as you consume the stream. Items arrive in their original order, and pagination stops when you stop consuming it.

## Contents

- [Installation](#installation)
- [Pagination modes](#pagination-modes)
- [Per-request options](#per-request-options)
- [Lazy collections](#lazy-collections)
- [Responses and failures](#responses-and-failures)
- [Request options and limits](#request-options-and-limits)
- [Testing](#testing)
- [License](#license)

## Installation

| Laravel Rust version | Supported Rust versions |
| --- | --- |
| 0.4 | 1.99+ |

```bash
cargo add laravel-rust-http-paginate@1.0.0
cargo add serde_json
```

Bring the `Paginate` extension trait into scope and call `paginate()` after configuring the GET request.

```rust
// Import the required client and types.
use laravel::stream::TryStreamExt;
use laravel::http::client;
use laravel_http_paginate::{Paginate, PaginationOptions};

// Configure pagination without sending any requests.
let products = client::get("https://api.example.com/products")
    .token("api-token")
    .accept_json()
    .paginate(PaginationOptions::default())?;

// Fetch pages as their individual products are consumed.
let mut items = products.iter();
while let Some(product) = items.try_next().await? {
    // Process product.
    println!("{product}");
}
```

By default, requests start with `?page=1`, read items from the response's `data` array, and continue until an empty array is returned. The examples below use the same imports and run inside Laravel's asynchronous application context.

There are no package migrations, routes, commands, configuration files, or service providers to register. Pagination uses Laravel's existing HTTP client. For more information about the underlying client, see the [Laravel HTTP client documentation](https://laravel.com/rust/docs/http-client).

## Pagination modes

Select **one strategy** with `page`, `cursor`, or `next`. Omitting all three uses numbered pages with the query parameter `page`. Passing more than one returns `Error::InvalidArgument` immediately, including when `.page("page")` is combined with a cursor or next link.

### Numbered pages (default)

```rust
// Use the default page query parameter.
let products = client::get("https://api.example.com/products")
    .paginate(PaginationOptions::default())?;

// Use the API's own page parameter.
let products = client::get("https://api.example.com/products")
    .paginate(PaginationOptions::default().page("page_number"))?;
```

The page number always starts at **1** and increases after each successful page. An existing value of the selected parameter is replaced. Unrelated query parameters are preserved without adding duplicate page parameters.

Pagination stops when the items array is empty. Without a page limit, one final request is needed to find that empty page. Page size and total-page metadata do not determine when pagination stops.

### Cursors

Pass the JSON path containing the **next cursor**, using Laravel's dot notation.

```rust
// Read the next cursor from nested response metadata.
let products = client::get("https://api.example.com/products")
    .paginate(PaginationOptions::default().cursor("meta.next_cursor"))?;
```

For this response, the following request includes `?cursor=abc123`.

```json
{
    "data": [{"id": 1}, {"id": 2}],
    "meta": {"next_cursor": "abc123"}
}
```

The cursor query parameter is always **`cursor`**. The `cursor` option selects the response path. To begin with an existing cursor, include it in the initial URL or use `PaginationOptions::default().query_parameters([("cursor", token)])`.

A missing, null, or blank cursor ends pagination. Strings and integers are accepted, including `"0"` and `0`. Repeated cursors return `Error::RepeatedCursor` before requesting the same token again. Other cursor types return `Error::InvalidCursor`.

### JSON next links

```rust
// Follow the next URL supplied in the JSON response.
let products = client::get("https://api.example.com/products")
    .paginate(PaginationOptions::default().next("links.next"))?;
```

```json
{
    "data": [{"id": 1}, {"id": 2}],
    "links": {"next": "https://api.example.com/products?page=2"}
}
```

Absolute and relative links are supported. Relative references such as `?page=2`, `/v2/products?page=2`, and `../products?page=2` resolve against the current page URL, including its effective location after redirects.

A missing, null, or blank next URL ends pagination. Repeated request URLs return `Error::RepeatedNextUrl` before being fetched again. URL fragments are ignored for loop detection. Non-string next URLs return `Error::InvalidNextUrl`.

### HTTP Link headers

The special value **`header`** is reserved for the HTTP Link strategy. JSON fields named `header` are ignored when this strategy is selected.

```rust
// Follow the next relation supplied in HTTP Link headers.
let products = client::get("https://api.example.com/products")
    .paginate(PaginationOptions::default().next("header"))?;
```

```http
Link: <https://api.example.com/products?page=2>; rel="next", <https://api.example.com/products?page=9>; rel="last"
```

The first applicable link with a `next` relation supplies the following URL. Multiple header fields, multiple relations, quoted parameters, and relative URLs are supported. Links with an explicit `anchor` are ignored because they describe a different context.

Pagination ends when no next relation exists. Repeated URLs use the same loop detection as JSON next links. Items still come from the JSON response body.

## Per-request options

```rust
// Read nested items while fetching up to five numbered pages.
let products = client::get("https://api.example.com/products").paginate(
    PaginationOptions::default()
        .page("page")
        .items("response.data.items")
        .limit(5),
)?;
```

| Argument or option | Default | Purpose |
| --- | --- | --- |
| `url` | Required | The initial GET endpoint supplied to Laravel's `get()`. Base URLs and URL templates work as usual. |
| `page` | `None` | The incrementing page query parameter. Uses `page` when no strategy is selected. |
| `cursor` | `None` | The JSON path containing the next cursor. Requests use the parameter `cursor`. |
| `next` | `None` | The JSON next-link path, or `header` for HTTP Link headers. |
| `items` | `"data"` | The dot-notation path containing a JSON array of items. |
| `limit` | `None` | The maximum number of pages to fetch, with no default cap. |
| `query` | `""` | Raw query defaults applied to the initial URL and resolved next links. |

Blank parameter names and paths are rejected. Leaving a strategy field as `None` is the same as omitting it. All pagination settings are supplied through `PaginationOptions`. The public fields also support Rust's struct update syntax.

```rust
// Supply named options in any order.
let options = PaginationOptions {
    items: "results".into(),
    limit: Some(5),
    ..PaginationOptions::default()
};
```

### Limit the number of pages

```rust
// Fetch up to five pages and retain every item.
let products = client::get("https://api.example.com/products")
    .paginate(PaginationOptions::default().limit(5))?;
```

The `limit` counts **pages**. Reaching it stops without a discovery request or reading another continuation token. Laravel's retries belong to the current page and can perform additional HTTP attempts. Zero and negative limits return `Error::InvalidArgument` immediately. Omit the limit for unrestricted traversal.

Use the stream's `take()` method to limit the number of items.

## Lazy collections

```rust
// Import the required client and types.
use laravel::stream::{StreamExt, TryStreamExt};
use serde_json::Value;

// Creating the collection sends no requests.
let products = client::get("https://api.example.com/products")
    .paginate(PaginationOptions::default())?;

// Consume individual products as each page arrives.
let mut items = products.iter();
while let Some(product) = items.try_next().await? {
    // Process product.
    println!("{product}");
}

// Fetch only the pages needed to retrieve ten items.
let first_ten: Vec<Value> = products.iter().take(10).try_collect().await?;
```

Pages are fetched one at a time. Items are returned in their original order as `serde_json::Value` values. Use `enumerate()` for continuous zero-based item indices. The package retains the current page in memory and tracks cursor or URL values to detect repeated pages.

Breaking a loop, dropping the stream, or using `take()` stops additional page requests. A fetched page is still downloaded in full. Standard asynchronous stream methods such as `map_ok()` and `try_next()` are available through `laravel::stream`. Methods such as `try_collect()` collect the returned items in memory.

The package's `LazyCollection` stores the request settings. Each call to `iter()` returns Laravel's `BoxStream` and starts an independent traversal from the initial URL. Consuming the same collection again sends new requests. The collection can be cloned and shared across independent application tasks.

## Responses and failures

Each response must have a successful 2xx status and contain valid JSON. The selected `items` path must resolve to a **JSON array**, even on the final page. Individual items retain the JSON types exposed by Laravel's `Response::json()`. JSON decoding uses the same default recursion limit of 128 as Laravel's response decoder.

```rust
// Extract items from the API's results array.
let products = client::get("https://api.example.com/products")
    .paginate(PaginationOptions::default().items("results"))?;

// Use dot notation for a nested item array.
let products = client::get("https://api.example.com/products")
    .paginate(PaginationOptions::default().items("response.data.items"))?;
```

Dot-notation wildcard paths can select values across nested item arrays and named objects. Missing or null item paths, scalar values, and JSON objects in place of item arrays return `Error::InvalidItems`. Invalid JSON, including an empty HTTP 204 response body, returns `Error::InvalidJson`. An empty items array ends numbered pagination. Cursor and link strategies continue when the response supplies a valid next cursor or link.

HTTP 4xx and 5xx responses retain Laravel's `client::Error::Status` inside `Error::Request`. Connection failures retain Laravel's `client::Error::Connection`. `Error::response()` exposes the response associated with a status failure. An unfollowed redirect or other non-successful status outside the HTTP error ranges returns `Error::UnsuccessfulStatus`.

Arguments are validated when `paginate()` is called. Network failures, invalid responses, and repeated cursors or URLs are reported during iteration. Items from earlier pages may already have been processed when a later page fails. Application callbacks and retry policies retain their normal Laravel behavior.

## Request options and limits

### Client setup

Configure the request before calling `paginate()`.

```rust
// Import the required client and types.
use laravel::time::ToSpan;

// Keep authentication and timeouts on every cursor request.
let products = client::get("https://api.example.com/products")
    .token("api-token")
    .timeout(10.seconds())
    .paginate(PaginationOptions::default().cursor("meta.next_cursor"))?;

// Apply tenant headers and Laravel's retry policy to every page.
let products = client::get("https://api.example.com/products")
    .token("api-token")
    .accept_json()
    .header("X-Tenant-ID", "42")
    .timeout(10.seconds())
    .retry(3, 100.milliseconds())
    .paginate(PaginationOptions::default())?;
```

Authentication, headers, timeouts, retry rules, request hooks, response hooks, transport options, request tracing, and fakes keep using Laravel's client. Pagination snapshots the request, so the original builder can still be used separately.

Laravel for Rust 0.4 prepares each page once and retries that prepared request. Its `retry_when()` callback receives the error and attempt number. Shared credential changes can apply to later pages through `Client::before_sending()`. The original prepared credentials are reused for attempts within the same page.

Base URLs and URL parameters are expanded by Laravel before pagination adds query values.

```rust
// Reuse a configured base URL and expand the resource name.
let products = client::base_url("https://api.example.com/v1")
    .get("{resource}?active=yes")
    .url_parameters([("resource", "products")])
    .paginate(PaginationOptions::default())?;
```

For an existing `Client` instance, import `PaginateClient` to paginate an endpoint directly.

```rust
// Import the required client and types.
use laravel::http::client::Client;
use laravel_http_paginate::PaginateClient;

// Preserve the custom client's defaults and shared connections.
let api = Client::new().user_agent("Catalog/1.0");
let products = api.paginate(
    "https://api.example.com/products",
    PaginationOptions::default(),
)?;
```

### Query defaults

Use `PaginationOptions::query_parameters()` or `PaginationOptions::query()` to set filters that should apply to every page when the API omits them. Structured defaults use name-value pairs. Nested filters can use bracketed parameter names or a raw query string.

```rust
// Apply default filters while allowing links to override them.
let products = client::get("https://api.example.com/products?active=yes")
    .paginate(PaginationOptions::default()
        .next("links.next")
        .query_parameters([("tenant", "42"), ("active", "no")]))?;

// Preserve repeated parameters and dotted names.
let options = PaginationOptions::default()
    .query("filter.name=Ada&tag=a&tag=b");
```

Values present in a page URL take precedence over pagination query defaults, and numbered pagination replaces its own parameter. For link strategies, the next URL controls the next request's path and query. Filters supplied only in the initial URL apply to that URL. Use pagination query defaults for filters that should apply to every page when the API leaves them out.

Laravel's native request `.query()` appends its values on every request. It works for fixed, non-conflicting filters, including values repeated identically in a link. Laravel 0.4 offers no public operation to remove or override these configured values. When a pagination value or next link conflicts with a native query value, consumption returns `Error::InvalidArgument` before sending the conflicting request. Use `PaginationOptions` whenever the API or paginator needs to override a query value.

Pagination sends asynchronous **GET** requests sequentially, with JSON item arrays at a non-empty path. The stream is consumed inside Laravel's application context. Further request configuration belongs before `paginate()`.

## Testing

### Test paginated requests in your application

Laravel's `client::fake()` and ordinary HTTP assertions work with pagination. Configure fakes before creating the collection, then consume the stream before asserting requests.

```rust
// Import the required client and types.
use laravel::stream::TryStreamExt;
use laravel::http::client;
use laravel_http_paginate::{Paginate, PaginationOptions};
use serde_json::{Value, json};

// Fake two populated pages and a terminal empty page.
let http = client::fake().prevent_stray_requests().with(
    "*",
    client::sequence()
        .push(json!({"data": [{"id": 1}, {"id": 2}]}))
        .push(json!({"data": [{"id": 3}]}))
        .push(json!({"data": []})),
);

// Confirm collection creation sends no requests.
let products = client::get("https://api.example.com/products")
    .paginate(PaginationOptions::default())?;
http.assert_nothing_sent();

// Consume the stream and verify the items and requests.
let items: Vec<Value> = products.iter().try_collect().await?;
assert_eq!(items, vec![json!({"id": 1}), json!({"id": 2}), json!({"id": 3})]);
http.assert_sent_count(3);
```

Include the terminal empty page in the request count for numbered pagination. Cursor and link strategies stop when their continuation value is missing, so return the same cursor or link metadata your API supplies in your fake responses.

### Run the package tests

```bash
cargo test
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
```

## License

Released under the [MIT license](LICENSE).
