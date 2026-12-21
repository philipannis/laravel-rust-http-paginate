//! Verify page limits and unrestricted traversal.

// Import the client, pagination API, and test helpers.
use laravel::http::client;
use laravel::stream::TryStreamExt;
use laravel_http_paginate::{Error, Paginate, PaginationOptions};
use serde_json::{Value, json};

// Import shared application and assertion helpers.
use super::{API_URL, app, fake};

/// Confirm every strategy retains all items up to its page limit.
#[tokio::test]
async fn limit_counts_pages_and_skips_continuation_metadata() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Exercise the default and every explicit strategy.
            for options in [
                PaginationOptions::default(),
                PaginationOptions::default().page("page"),
                PaginationOptions::default().cursor("cursor"),
                PaginationOptions::default().next("next"),
                PaginationOptions::default().next("header"),
            ] {
                // Advertise another page on both responses.
                let http = fake().with(
                    "*",
                    client::sequence()
                        .push(
                            client::response()
                                .json(json!({"data":[1,2],"cursor":"second","next":"?page=2"}))
                                .header("Link", "<?page=2>; rel=next"),
                        )
                        .push(
                            client::response()
                                .json(json!({"data":[3,4],"cursor":false,"next":false}))
                                .header("Link", "<?page=2>; rel=next"),
                        ),
                );
                let users = client::get(API_URL).paginate(options.limit(2)).unwrap();

                // Retain every item without processing the invalid final metadata.
                assert_eq!(
                    users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                    vec![json!(1), json!(2), json!(3), json!(4)]
                );
                http.assert_sent_count(2);
            }
        })
        .await;
}

/// Confirm invalid limits fail before a collection is returned.
#[tokio::test]
async fn invalid_limits_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply both zero and negative page limits.
            let http = fake();
            for limit in [0, -1] {
                // Verify the documented validation message.
                let error = client::get(API_URL)
                    .paginate(PaginationOptions::default().limit(limit))
                    .unwrap_err();
                assert!(matches!(error, Error::InvalidArgument(_)));
                assert_eq!(
                    error.to_string(),
                    "The HTTP paginate limit must be a positive number of pages."
                );
            }

            // Keep invalid arguments out of the transport.
            http.assert_nothing_sent();
        })
        .await;
}

/// Confirm omission permits more than a short default page budget.
#[tokio::test]
async fn omitted_limit_has_no_arbitrary_cap() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Prepare 101 populated pages and a terminal empty page.
            let mut sequence = client::sequence();
            for number in 1..=101 {
                sequence = sequence.push(json!({"data":[number]}));
            }
            let http = fake().with("*", sequence.push(json!({"data":[]})));
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();

            // Include every page and the terminal request.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                (1..=101).map(|number| json!(number)).collect::<Vec<_>>()
            );
            http.assert_sent_count(102);
        })
        .await;
}
