//! Verify lazy execution, early stopping, and independent traversals.

// Import the client, pagination API, and test helpers.
use laravel::http::client;
use laravel::stream::{StreamExt, TryStreamExt};
use laravel_http_paginate::{Paginate, PaginationOptions};
use serde_json::{Value, json};

// Import shared application and assertion helpers.
use super::{API_URL, app, fake};

/// Confirm requests run only when the stream needs another page.
#[tokio::test]
async fn pages_are_fetched_only_as_items_are_consumed() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply two populated pages followed by an empty page.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[1,2]}))
                    .push(json!({"data":[3]}))
                    .push(json!({"data":[]})),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();
            let mut items = users.iter();
            http.assert_nothing_sent();

            // Consume the first page without accessing the following page.
            assert_eq!(items.try_next().await.unwrap(), Some(json!(1)));
            assert_eq!(items.try_next().await.unwrap(), Some(json!(2)));
            http.assert_sent_count(1);

            // Polling again fetches the second page, then the terminal page.
            assert_eq!(items.try_next().await.unwrap(), Some(json!(3)));
            http.assert_sent_count(2);
            assert_eq!(items.try_next().await.unwrap(), None);
            http.assert_sent_count(3);
        })
        .await;
}

/// Confirm taking one page does not send a discovery request.
#[tokio::test]
async fn take_does_not_fetch_an_unnecessary_page() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Return exactly two items on the first page.
            let http = fake().with("*", json!({"data":[1,2]}));
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();

            // Take both items and avoid a second request.
            assert_eq!(
                users
                    .iter()
                    .take(2)
                    .try_collect::<Vec<Value>>()
                    .await
                    .unwrap(),
                vec![json!(1), json!(2)]
            );
            http.assert_sent_count(1);
        })
        .await;
}

/// Confirm taking items fetches only the required pages.
#[tokio::test]
async fn take_fetches_only_enough_pages_for_the_requested_items() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply two populated pages with four distinct items.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[1,2]}))
                    .push(json!({"data":[3,4]})),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();

            // Take three items from exactly two pages.
            assert_eq!(
                users
                    .iter()
                    .take(3)
                    .try_collect::<Vec<Value>>()
                    .await
                    .unwrap(),
                vec![json!(1), json!(2), json!(3)]
            );
            http.assert_sent_count(2);
        })
        .await;
}

/// Confirm taking zero items leaves the transport untouched.
#[tokio::test]
async fn take_zero_does_not_send_a_request() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Create a collection without supplying any fake responses.
            let http = fake();
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();

            // Take zero items and verify no requests were sent.
            assert!(
                users
                    .iter()
                    .take(0)
                    .try_collect::<Vec<Value>>()
                    .await
                    .unwrap()
                    .is_empty()
            );
            http.assert_nothing_sent();
        })
        .await;
}

/// Confirm breaking iteration and dropping the stream stop further requests.
#[tokio::test]
async fn breaking_iteration_stops_requests() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply a page with several items.
            let http = fake().with("*", json!({"data":[1,2,3]}));
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();
            let mut items = users.iter();

            // Stop after the first item and drop the partial stream.
            assert_eq!(items.try_next().await.unwrap(), Some(json!(1)));
            drop(items);
            http.assert_sent_count(1);
        })
        .await;
}

/// Confirm completed traversals restart from the initial URL.
#[tokio::test]
async fn independent_traversals_start_from_the_first_page() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Exercise all strategies with a populated and a terminal page.
            for options in [
                PaginationOptions::default().page("page"),
                PaginationOptions::default().cursor("cursor"),
                PaginationOptions::default().next("next"),
                PaginationOptions::default().next("header"),
            ] {
                // Supply the same response sequence twice.
                let first = client::response()
                    .json(json!({"data":[1],"cursor":"second","next":"?page=2"}))
                    .header("Link", "<?page=2>; rel=next");
                let second = client::response().json(json!({"data":[]}));
                let http = fake().with(
                    "*",
                    client::sequence()
                        .push(first.clone())
                        .push(second.clone())
                        .push(first)
                        .push(second),
                );
                let users = client::get(API_URL).paginate(options).unwrap();

                // Finish both streams using the same captured collection.
                assert_eq!(
                    users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                    vec![json!(1)]
                );
                assert_eq!(
                    users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                    vec![json!(1)]
                );

                // Compare the request sequence of each completed traversal.
                let sent = http.sent();
                http.assert_sent_count(4);
                assert_eq!(sent[0].url(), sent[2].url());
                assert_eq!(sent[1].url(), sent[3].url());
            }
        })
        .await;
}

/// Confirm each traversal begins at its own first page.
#[tokio::test]
async fn independent_traversals_restart_every_strategy() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Exercise independent state for all pagination strategies.
            for options in [
                PaginationOptions::default(),
                PaginationOptions::default().cursor("cursor"),
                PaginationOptions::default().next("next"),
                PaginationOptions::default().next("header"),
            ] {
                // Return the same continuation on every request.
                let http = fake().with(
                    "*",
                    client::response()
                        .json(json!({"data":[1],"cursor":"second","next":"?page=2"}))
                        .header("Link", "<?page=2>; rel=next"),
                );
                let users = client::get(API_URL).paginate(options.limit(2)).unwrap();
                let mut first = users.iter();
                let mut second = users.iter();

                // Interleave traversals and compare their requested URLs.
                assert_eq!(first.try_next().await.unwrap(), Some(json!(1)));
                assert_eq!(second.try_next().await.unwrap(), Some(json!(1)));
                assert_eq!(first.try_next().await.unwrap(), Some(json!(1)));
                assert_eq!(second.try_next().await.unwrap(), Some(json!(1)));
                let sent = http.sent();
                assert_eq!(sent[0].url(), sent[1].url());
                assert_eq!(sent[2].url(), sent[3].url());
                http.assert_sent_count(4);
            }
        })
        .await;
}
