//! Verify cursor extraction, termination, and cycle detection.

// Import the client, pagination API, and test helpers.
use laravel::http::client;
use laravel::stream::TryStreamExt;
use laravel_http_paginate::{Error, Paginate, PaginationOptions};
use serde_json::{Value, json};

// Import shared application and assertion helpers.
use super::{API_URL, app, assert_urls, fake};

/// Confirm nested cursors replace previous tokens and preserve filters.
#[tokio::test]
async fn nested_cursors_are_sent_on_following_requests() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply two continuation tokens and a terminal null token.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data": [1], "meta": {"next_cursor": "a+b/=="}}))
                    .push(json!({"data": [2], "meta": {"next_cursor": "last"}}))
                    .push(json!({"data": [3], "meta": {"next_cursor": null}})),
            );
            let users = client::get(format!("{API_URL}?active=yes"))
                .paginate(PaginationOptions::default().cursor("meta.next_cursor"))
                .unwrap();

            // Retain every item and preserve the active filter.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1), json!(2), json!(3)]
            );
            assert_urls(
                &http,
                &[
                    "https://api.example.test/users?active=yes",
                    "https://api.example.test/users?active=yes&cursor=a%2Bb/%3D%3D",
                    "https://api.example.test/users?active=yes&cursor=last",
                ],
            );
        })
        .await;
}

/// Confirm missing, null, and blank tokens end traversal.
#[tokio::test]
async fn terminal_cursors_do_not_request_another_page() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Cover omitted metadata, omitted paths, and empty values.
            for response in [
                json!({"data":[1]}),
                json!({"data":[1], "meta":{}}),
                json!({"data":[1], "meta":{"next_cursor":null}}),
                json!({"data":[1], "meta":{"next_cursor":""}}),
                json!({"data":[1], "meta":{"next_cursor":" \t"}}),
            ] {
                // Return one item and the selected terminal metadata.
                let http = fake().with("*", client::sequence().push(response));
                let users = client::get(API_URL)
                    .paginate(PaginationOptions::default().cursor("meta.next_cursor"))
                    .unwrap();

                // Yield the last item without a discovery request.
                assert_eq!(
                    users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                    vec![json!(1)]
                );
                http.assert_sent_count(1);
            }
        })
        .await;
}

/// Confirm both JSON representations of zero are valid cursors.
#[tokio::test]
async fn zero_cursors_are_followed() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Exercise integer and string zero tokens.
            for cursor in [json!(0), json!("0")] {
                // Advertise a zero cursor on an empty initial page.
                let http = fake().with(
                    "*",
                    client::sequence()
                        .push(json!({"data":[], "next_cursor":cursor}))
                        .push(json!({"data":[1]})),
                );
                let users = client::get(API_URL)
                    .paginate(PaginationOptions::default().cursor("next_cursor"))
                    .unwrap();

                // Follow the token and retrieve the final item.
                assert_eq!(
                    users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                    vec![json!(1)]
                );
                assert_urls(&http, &[API_URL, "https://api.example.test/users?cursor=0"]);
            }
        })
        .await;
}

/// Confirm cycles fail before a previously used token is requested.
#[tokio::test]
async fn repeated_cursor_cycles_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Return a token used earlier in the traversal.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[1], "next":"first"}))
                    .push(json!({"data":[2], "next":"second"}))
                    .push(json!({"data":[3], "next":"first"})),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default().cursor("next"))
                .unwrap();
            let mut items = users.iter();

            // Yield all fetched items before rejecting the cycle.
            for number in 1..=3 {
                assert_eq!(items.try_next().await.unwrap(), Some(json!(number)));
            }
            assert!(matches!(items.try_next().await, Err(Error::RepeatedCursor)));
            http.assert_sent_count(3);
        })
        .await;
}

/// Confirm an initial cursor participates in loop detection.
#[tokio::test]
async fn initial_cursor_is_not_requested_twice() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Test an initial cursor from the URL and from query defaults.
            for (url, options) in [
                (
                    format!("{API_URL}?cursor=initial"),
                    PaginationOptions::default(),
                ),
                (
                    API_URL.to_owned(),
                    PaginationOptions::default().query("cursor=initial"),
                ),
            ] {
                // Return the same token on the first page.
                let http = fake().with(
                    "*",
                    client::sequence().push(json!({"data":[1], "next":"initial"})),
                );
                let users = client::get(url).paginate(options.cursor("next")).unwrap();
                let mut items = users.iter();

                // Reject the repeated token before sending another request.
                assert_eq!(items.try_next().await.unwrap(), Some(json!(1)));
                assert!(matches!(items.try_next().await, Err(Error::RepeatedCursor)));
                http.assert_sent_count(1);
            }
        })
        .await;
}

/// Confirm initial cursor defaults are replaced and other defaults survive.
#[tokio::test]
async fn configured_cursor_and_query_defaults_are_preserved() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply a valid continuation on an empty page.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[], "next":"second"}))
                    .push(json!({"data":[1]})),
            );
            let users = client::get(API_URL)
                .paginate(
                    PaginationOptions::default()
                        .cursor("next")
                        .query_parameters([("tenant", "42"), ("cursor", "initial")]),
                )
                .unwrap();

            // Retain the tenant while replacing the initial cursor.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1)]
            );
            assert_urls(
                &http,
                &[
                    "https://api.example.test/users?tenant=42&cursor=initial",
                    "https://api.example.test/users?tenant=42&cursor=second",
                ],
            );
        })
        .await;
}

/// Confirm malformed cursor types fail during consumption.
#[tokio::test]
async fn invalid_cursor_values_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Reject booleans, fractions, arrays, and objects.
            for cursor in [
                json!(false),
                json!(true),
                json!(1.5),
                json!(["token"]),
                json!({"token":"abc"}),
            ] {
                // Supply malformed metadata after a valid item.
                let http = fake().with("*", json!({"data":[1], "next":cursor}));
                let users = client::get(API_URL)
                    .paginate(PaginationOptions::default().cursor("next"))
                    .unwrap();
                let mut items = users.iter();

                // Yield the item and report the terminal error once.
                assert_eq!(items.try_next().await.unwrap(), Some(json!(1)));
                assert!(matches!(items.try_next().await, Err(Error::InvalidCursor)));
                assert_eq!(items.try_next().await.unwrap(), None);
                http.assert_sent_count(1);
            }
        })
        .await;
}
