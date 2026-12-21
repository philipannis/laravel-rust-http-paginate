//! Verify the public client extensions and argument validation.

// Import the client, pagination API, and test helpers.
use laravel::http::client::{self, Client};
use laravel::stream::{BoxStream, TryStreamExt};
use laravel_http_paginate::{Error, LazyCollection, Paginate, PaginateClient, PaginationOptions};
use serde_json::{Value, json};

// Import shared application and assertion helpers.
use super::{API_URL, app, fake};

/// Confirm the HTTP client returns a native lazy collection.
#[tokio::test]
async fn client_helper_returns_a_lazy_collection() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Capture a request without configuring any fake responses.
            let http = fake();
            let users: LazyCollection = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();
            let _items: BoxStream<'static, laravel_http_paginate::Result<Value>> = users.iter();

            // Confirm collection and stream creation send no requests.
            http.assert_nothing_sent();
        })
        .await;
}

/// Confirm named options work on configured requests.
#[tokio::test]
async fn configured_request_accepts_named_options() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Return one nested item for a collection limited to one page.
            let http = fake().with("*", json!({"response":{"items":[1]}}));
            let users = client::get(API_URL)
                .token("api-token")
                .paginate(PaginationOptions {
                    items: "response.items".into(),
                    limit: Some(1),
                    page: Some("number".into()),
                    ..PaginationOptions::default()
                })
                .unwrap();

            // Verify the nested item, page parameter, and authentication.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1)]
            );
            http.assert_sent(|request| {
                request.has_header("authorization", "Bearer api-token")
                    && request.url().ends_with("?number=1")
            });
            http.assert_sent_count(1);
        })
        .await;
}

/// Confirm the extension works directly on a Laravel client instance.
#[tokio::test]
async fn configured_client_supports_the_paginate_extension() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Capture pagination directly through the configured client.
            let http = fake().with("*", json!({"data":[1]}));
            let client = Client::new().user_agent("Catalog/1.0");
            let users = client
                .paginate(API_URL, PaginationOptions::default().limit(1))
                .unwrap();
            http.assert_nothing_sent();

            // Retain the client configuration when the stream is consumed.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1)]
            );
            http.assert_sent(|request| request.has_header("user-agent", "Catalog/1.0"));
            http.assert_sent_count(1);
        })
        .await;
}

/// Confirm conflicting strategies fail immediately.
#[tokio::test]
async fn conflicting_strategies_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Test every incompatible strategy combination.
            let http = fake();
            for options in [
                PaginationOptions::default().page("page").cursor("cursor"),
                PaginationOptions::default().page("page").next("next"),
                PaginationOptions::default().cursor("cursor").next("next"),
                PaginationOptions::default()
                    .page("page")
                    .cursor("cursor")
                    .next("header"),
            ] {
                // Require the documented conflict error.
                let error = client::get(API_URL).paginate(options).unwrap_err();
                assert!(matches!(error, Error::InvalidArgument(_)));
                assert_eq!(
                    error.to_string(),
                    "HTTP paginate accepts only one of page, cursor, or next."
                );
            }

            // Confirm validation never reaches the transport.
            http.assert_nothing_sent();
        })
        .await;
}

/// Confirm blank strategy names and item paths are rejected.
#[tokio::test]
async fn blank_names_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Check both empty and whitespace-only settings.
            let http = fake();
            for blank in ["", "  "] {
                // Supply each blank name independently.
                for (name, options) in [
                    ("page", PaginationOptions::default().page(blank)),
                    ("cursor", PaginationOptions::default().cursor(blank)),
                    ("next", PaginationOptions::default().next(blank)),
                    ("items", PaginationOptions::default().items(blank)),
                ] {
                    // Require the corresponding validation message.
                    let error = client::get(API_URL).paginate(options).unwrap_err();
                    assert!(matches!(error, Error::InvalidArgument(_)));
                    assert_eq!(
                        error.to_string(),
                        format!("The HTTP paginate {name} must not be empty.")
                    );
                }
            }

            // Keep invalid paths out of the transport.
            http.assert_nothing_sent();
        })
        .await;
}

/// Confirm invalid endpoints fail before iteration.
#[tokio::test]
async fn empty_and_invalid_urls_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Attempt pagination without a supported endpoint.
            let http = fake();
            for url in ["", "  ", "missing-base", "ftp://api.example.test/users"] {
                assert!(
                    client::get(url)
                        .paginate(PaginationOptions::default())
                        .is_err()
                );
            }

            // Confirm endpoint validation never sends a request.
            http.assert_nothing_sent();
        })
        .await;
}

/// Confirm pagination requires GET requests.
#[tokio::test]
async fn non_get_requests_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Attempt pagination through every other request verb.
            let http = fake();
            for request in [
                client::post(API_URL),
                client::put(API_URL),
                client::patch(API_URL),
                client::delete(API_URL),
                client::head(API_URL),
            ] {
                assert!(matches!(
                    request.paginate(PaginationOptions::default()),
                    Err(Error::InvalidArgument(_))
                ));
            }

            // Validate the method before reaching the transport.
            http.assert_nothing_sent();
        })
        .await;
}
