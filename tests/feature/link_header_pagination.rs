//! Verify pagination using the HTTP Link header selector.

// Import the client, pagination API, and test helpers.
use laravel::http::client;
use laravel::stream::TryStreamExt;
use laravel_http_paginate::{Error, Paginate, PaginationOptions};
use serde_json::{Value, json};

// Import shared application and assertion helpers.
use super::{API_URL, app, assert_urls, fake};

/// Confirm relation lists and URI punctuation preserve the next target.
#[tokio::test]
async fn next_relations_are_followed() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Mix quoted punctuation and URI delimiters in the Link header.
            let link = concat!(
                "<?page=1>; rel=first, <?page=9>; rel=last, ",
                "<?page=2&filter=a,b;c>; title=\"Pages, with; punctuation\"; rel=\"alternate NEXT\""
            );
            let http = fake().with(
                "*",
                client::sequence()
                    .push(
                        client::response()
                            .json(json!({"data":[1]}))
                            .header("Link", link),
                    )
                    .push(
                        client::response()
                            .json(json!({"data":[2]}))
                            .header("Link", "<?page=1>; rel=prev"),
                    ),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default().next("header"))
                .unwrap();

            // Follow only the next relation and stop at a previous link.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1), json!(2)]
            );
            assert_urls(
                &http,
                &[
                    API_URL,
                    "https://api.example.test/users?page=2&filter=a,b;c",
                ],
            );
        })
        .await;
}

/// Confirm a missing Link header terminates pagination.
#[tokio::test]
async fn missing_link_header_terminates_pagination() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply a page without a Link header.
            let http = fake().with("*", client::sequence().push(json!({"data":[1]})));
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default().next("header"))
                .unwrap();

            // Yield the item and stop after one request.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1)]
            );
            http.assert_sent_count(1);
        })
        .await;
}

/// Confirm the reserved selector only reads HTTP Link metadata.
#[tokio::test]
async fn header_is_reserved_for_the_http_link_strategy() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Advertise a JSON header field without a Link header.
            let http = fake().with(
                "*",
                client::sequence().push(json!({"data":[1],"header":"?page=2"})),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default().next("header"))
                .unwrap();

            // Ignore the JSON field and stop after one request.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1)]
            );
            http.assert_sent_count(1);
        })
        .await;
}

/// Confirm an empty page still follows an available next relation.
#[tokio::test]
async fn an_empty_page_can_still_supply_a_next_link() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Advertise a root-relative link on an empty first page.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(
                        client::response()
                            .json(json!({"data":[]}))
                            .header("Link", "</v2/users?page=2>; rel=next"),
                    )
                    .push(json!({"data":[2]})),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default().next("header"))
                .unwrap();

            // Continue through the empty array and retain the final item.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(2)]
            );
            assert_urls(
                &http,
                &[API_URL, "https://api.example.test/v2/users?page=2"],
            );
        })
        .await;
}

/// Confirm repeated Link URLs fail before another request is sent.
#[tokio::test]
async fn repeated_link_urls_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Point next to the initial URL with another fragment.
            let http = fake().with(
                "*",
                client::response()
                    .json(json!({"data":[]}))
                    .header("Link", &format!("<{API_URL}#other>; rel=next")),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default().next("header"))
                .unwrap();

            // Reject the repeated URL even when the page is empty.
            assert!(matches!(
                users.iter().try_next().await,
                Err(Error::RepeatedNextUrl)
            ));
            http.assert_sent_count(1);
        })
        .await;
}
