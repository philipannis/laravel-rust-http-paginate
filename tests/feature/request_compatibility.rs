//! Verify request options, hooks, retries, and builder isolation.

// Import the client, pagination API, and test helpers.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

// Import Laravel's client and the pagination API.
use laravel::stream::TryStreamExt;
use laravel::{
    http::client::{self, Client, Error as ClientError},
    time::ToSpan,
};
use laravel_http_paginate::{Error, Paginate, PaginationOptions};
use serde_json::{Value, json};

// Import shared application and assertion helpers.
use super::{API_URL, app, assert_urls, fake};

/// Confirm request configuration is preserved by every strategy.
#[tokio::test]
async fn request_configuration_is_preserved_on_every_page() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Exercise each strategy with its expected initial and next query.
            let cases = [
                (
                    PaginationOptions::default().page("page"),
                    "page=1&active=yes",
                    "page=2&active=yes",
                ),
                (
                    PaginationOptions::default().cursor("next_cursor"),
                    "active=yes",
                    "cursor=second&active=yes",
                ),
                (
                    PaginationOptions::default().next("next"),
                    "active=yes",
                    "page=2&active=yes",
                ),
                (
                    PaginationOptions::default().next("header"),
                    "active=yes",
                    "page=2&active=yes",
                ),
            ];
            for (options, first, second) in cases {
                // Supply continuation metadata for every strategy.
                let http = fake().with(
                    "*",
                    client::sequence()
                        .push(
                            client::response()
                                .json(json!({"data":[1], "next_cursor":"second", "next":"?page=2"}))
                                .header("Link", "<?page=2>; rel=next"),
                        )
                        .push(json!({"data":[]})),
                );

                // Apply authentication, timeout, headers, and query defaults.
                let users = Client::new()
                    .connect_timeout(4.seconds())
                    .get(API_URL)
                    .token("secret")
                    .accept_json()
                    .header("x-tenant", "42")
                    .timeout(10.seconds())
                    .query([("active", "yes")])
                    .paginate(options)
                    .unwrap();

                // Consume both pages and verify their requested URLs.
                assert_eq!(
                    users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                    vec![json!(1)]
                );
                let first = format!("{API_URL}?{first}");
                let second = format!("{API_URL}?{second}");
                assert_urls(&http, &[&first, &second]);

                // Require the configured headers and GET verb on every page.
                for request in http.sent() {
                    assert!(request.has_header("authorization", "Bearer secret"));
                    assert!(request.has_header("accept", "application/json"));
                    assert!(request.has_header("x-tenant", "42"));
                    assert_eq!(request.method(), http::Method::GET);
                }
            }
        })
        .await;
}

/// Confirm Laravel's request and response hooks run on every page.
#[tokio::test]
async fn request_and_response_hooks_are_preserved() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Capture prepared URLs and received response counts.
            let prepared = Arc::new(Mutex::new(Vec::new()));
            let received = Arc::new(AtomicUsize::new(0));
            let client = Client::new()
                .before_sending({
                    let prepared = prepared.clone();
                    move |request| {
                        // Observe the prepared URL and add a request header.
                        prepared
                            .lock()
                            .unwrap()
                            .push(request.url().unwrap().to_string());
                        request.header("x-hook", "applied")
                    }
                })
                .after_response({
                    let received = received.clone();
                    move |_| {
                        // Count each response through Laravel's hook.
                        received.fetch_add(1, Ordering::SeqCst);
                    }
                });

            // Consume a populated page and a terminal empty page.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[1]}))
                    .push(json!({"data":[]})),
            );
            let users = client
                .get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1)]
            );

            // Verify each native hook saw both page transfers.
            assert_eq!(
                *prepared.lock().unwrap(),
                [format!("{API_URL}?page=1"), format!("{API_URL}?page=2")]
            );
            assert_eq!(received.load(Ordering::SeqCst), 2);
            http.assert_sent_count(2);
            for request in http.sent() {
                assert!(request.has_header("x-hook", "applied"));
            }
        })
        .await;
}

/// Confirm the caller's retry policy applies independently to each page.
#[tokio::test]
async fn retries_are_preserved_and_do_not_count_as_pages() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Fail once on each page before returning a successful response.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(503)
                    .push(json!({"data":[1]}))
                    .push(503)
                    .push(json!({"data":[2]})),
            );
            // Observe the native retry callback for each failed attempt.
            let retries = Arc::new(AtomicUsize::new(0));
            let users = client::get(API_URL)
                .retry(2, 100.milliseconds())
                .retry_when({
                    let retries = retries.clone();
                    move |error, attempt| {
                        // Check the failure status and attempt number.
                        assert_eq!(error.response().unwrap().status(), 503);
                        assert_eq!(attempt, 1);
                        retries.fetch_add(1, Ordering::SeqCst);
                        true
                    }
                })
                .paginate(PaginationOptions::default().limit(2))
                .unwrap();

            // Keep two pages despite four HTTP attempts.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1), json!(2)]
            );
            assert_urls(
                &http,
                &[
                    "https://api.example.test/users?page=1",
                    "https://api.example.test/users?page=1",
                    "https://api.example.test/users?page=2",
                    "https://api.example.test/users?page=2",
                ],
            );
            assert_eq!(retries.load(Ordering::SeqCst), 2);
        })
        .await;
}

/// Confirm shared credential changes apply to later prepared pages.
#[tokio::test]
async fn refreshed_credentials_are_retained_on_following_pages() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Fail the initial credential once, then return both pages.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(401)
                    .push(json!({"data":[1]}))
                    .push(json!({"data":[]})),
            );

            // Read the current credential before Laravel prepares each page.
            let refreshed = Arc::new(AtomicBool::new(false));
            let client = Client::new().before_sending({
                let refreshed = refreshed.clone();
                move |request| {
                    // Use the refreshed credential when available.
                    if refreshed.load(Ordering::SeqCst) {
                        request.token("refreshed-token")
                    } else {
                        request.token("expired-token")
                    }
                }
            });

            // Update shared state through Laravel's retry callback.
            let users = client
                .get(API_URL)
                .retry(2, 1.milliseconds())
                .retry_when({
                    let refreshed = refreshed.clone();
                    move |error, attempt| {
                        // Refresh the credential after an unauthorized response.
                        assert_eq!(error.response().unwrap().status(), 401);
                        assert_eq!(attempt, 1);
                        refreshed.store(true, Ordering::SeqCst);
                        true
                    }
                })
                .paginate(PaginationOptions::default())
                .unwrap();

            // Consume both pages using Laravel's native retry behavior.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1)]
            );
            let sent = http.sent();
            assert_eq!(sent.len(), 3);

            // Laravel reuses the prepared credential on the in-flight retry.
            assert!(sent[0].has_header("authorization", "Bearer expired-token"));
            assert!(sent[1].has_header("authorization", "Bearer expired-token"));

            // The following page receives the refreshed credential.
            assert!(sent[2].has_header("authorization", "Bearer refreshed-token"));
        })
        .await;
}

/// Confirm exhausted retries preserve Laravel's status error.
#[tokio::test]
async fn exhausted_retries_reject_http_errors() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Exhaust both permitted attempts with a server error.
            let http = fake().with("*", client::sequence().push(503).push(503));
            let users = client::get(API_URL)
                .retry(2, 1.milliseconds())
                .paginate(PaginationOptions::default())
                .unwrap();

            // Require the native status error after the final attempt.
            assert!(matches!(
                users.iter().try_next().await,
                Err(Error::Request(ClientError::Status(_)))
            ));
            http.assert_sent_count(2);
        })
        .await;
}

/// Confirm pagination does not mutate the original builder.
#[tokio::test]
async fn pagination_does_not_mutate_the_original_builder() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Retain a configured request before starting pagination.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[1]}))
                    .push(json!({"data":[]}))
                    .push(json!({"ok":true})),
            );
            let request = client::get(API_URL)
                .token("original")
                .query([("tenant", "42")]);
            let users = request.paginate(PaginationOptions::default()).unwrap();

            // Consume pagination and reuse the original request.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1)]
            );
            request.send().await.unwrap();

            // Keep page parameters out of the ordinary request.
            assert_urls(
                &http,
                &[
                    "https://api.example.test/users?page=1&tenant=42",
                    "https://api.example.test/users?page=2&tenant=42",
                    "https://api.example.test/users?tenant=42",
                ],
            );
            for request in http.sent() {
                assert!(request.has_header("authorization", "Bearer original"));
            }
        })
        .await;
}

/// Confirm later request changes do not alter a captured collection.
#[tokio::test]
async fn later_builder_option_changes_do_not_change_the_collection() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Capture the original credentials, URL, and query defaults.
            let http = fake().with("*", json!({"data":[]}));
            let request = client::get(API_URL)
                .token("original-token")
                .query([("tenant", "42")]);
            let users = request.paginate(PaginationOptions::default()).unwrap();

            // Reconfigure the original builder before starting the stream.
            let changed = request.token("different-token").query([("tenant", "99")]);
            changed.send().await.unwrap();
            assert!(
                users
                    .iter()
                    .try_collect::<Vec<Value>>()
                    .await
                    .unwrap()
                    .is_empty()
            );

            // Require the captured credential and query on the paginated request.
            let sent = http.sent();
            assert!(sent[0].has_header("authorization", "Bearer different-token"));
            assert!(sent[1].has_header("authorization", "Bearer original-token"));
            assert_eq!(
                sent[1].url(),
                "https://api.example.test/users?page=1&tenant=42"
            );
        })
        .await;
}

/// Confirm native query values are retained without duplicate link parameters.
#[tokio::test]
async fn matching_native_queries_are_not_duplicated() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Include an existing native query parameter in the next link.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[1],"next":"?tenant=42&page=2"}))
                    .push(json!({"data":[2]})),
            );
            let users = client::get(API_URL)
                .query([("tenant", "42")])
                .paginate(PaginationOptions::default().next("next"))
                .unwrap();

            // Send the tenant exactly once on each page.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1), json!(2)]
            );
            assert_urls(
                &http,
                &[
                    "https://api.example.test/users?tenant=42",
                    "https://api.example.test/users?page=2&tenant=42",
                ],
            );
        })
        .await;
}

/// Confirm conflicting native query parameters fail before sending duplicates.
#[tokio::test]
async fn conflicting_native_queries_require_pagination_defaults() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Use a fixed page parameter on Laravel's append-only query builder.
            let http = fake();
            let users = client::get(API_URL)
                .query([("page", 99)])
                .paginate(PaginationOptions::default())
                .unwrap();

            // Reject the conflict and tell the caller where to supply defaults.
            let error = users.iter().try_next().await.unwrap_err();
            assert!(matches!(error, Error::InvalidArgument(_)));
            assert!(error.to_string().contains("PaginationOptions::query()"));
            http.assert_nothing_sent();
        })
        .await;
}

/// Confirm native default conflicts in next links fail before the next request.
#[tokio::test]
async fn conflicting_native_link_queries_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply a next link with a conflicting native query value.
            let http = fake().with(
                "*",
                client::sequence().push(json!({"data":[1], "next":"?tenant=99"})),
            );
            let users = client::get(API_URL)
                .query([("tenant", "42")])
                .paginate(PaginationOptions::default().next("next"))
                .unwrap();
            let mut items = users.iter();

            // Deliver the first item and reject the conflicting next request.
            assert_eq!(items.try_next().await.unwrap(), Some(json!(1)));
            assert!(matches!(
                items.try_next().await,
                Err(Error::InvalidArgument(_))
            ));
            http.assert_sent_count(1);
        })
        .await;
}
