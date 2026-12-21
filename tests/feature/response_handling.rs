//! Verify HTTP errors, JSON validation, and response item types.

// Import the client, pagination API, and test helpers.
use laravel::http::client::{self, Error as ClientError};
use laravel::stream::TryStreamExt;
use laravel_http_paginate::{Error, Paginate, PaginationOptions};
use serde_json::json;

// Import shared application and assertion helpers.
use super::{API_URL, app, fake};

/// Confirm HTTP status errors retain Laravel's original response.
#[tokio::test]
async fn http_errors_preserve_laravel_errors() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Exercise client and server HTTP errors.
            for status in [401u16, 404, 429, 500, 503] {
                // Return the selected status with its original body.
                let http = fake().with(
                    "*",
                    client::response()
                        .status(status)
                        .json(json!({"error":"failure"})),
                );
                let users = client::get(API_URL)
                    .paginate(PaginationOptions::default())
                    .unwrap();
                let error = users.iter().try_next().await.unwrap_err();

                // Preserve the native status error and body.
                assert!(matches!(error, Error::Request(ClientError::Status(_))));
                assert_eq!(error.response().unwrap().status(), status);
                assert_eq!(
                    error
                        .response()
                        .unwrap()
                        .json::<serde_json::Value>()
                        .unwrap(),
                    json!({"error":"failure"})
                );
                http.assert_sent_count(1);
            }
        })
        .await;
}

/// Confirm malformed JSON is rejected during consumption.
#[tokio::test]
async fn invalid_json_is_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Cover empty, HTML, truncated, and trailing JSON content.
            for body in [
                "",
                "<html>API failure</html>",
                r#"{"data": ["#,
                r#"{"data": []} trailing"#,
            ] {
                // Return the malformed body with a successful status.
                let http = fake().with("*", client::response().body(body));
                let users = client::get(API_URL)
                    .paginate(PaginationOptions::default())
                    .unwrap();

                // Preserve the decoding error and stop at the first page.
                let error = users.iter().try_next().await.unwrap_err();
                assert!(matches!(error, Error::InvalidJson(_)));
                assert!(std::error::Error::source(&error).is_some());
                http.assert_sent_count(1);
            }
        })
        .await;
}

/// Confirm the selected item path requires an actual JSON array.
#[tokio::test]
async fn invalid_item_structures_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Cover missing items, every scalar type, and object values.
            let bodies = [
                r#"{"other":[]}"#,
                r#"{"data":null}"#,
                r#"{"data":"users"}"#,
                r#"{"data":false}"#,
                r#"{"data":1}"#,
                r#"{"data":{}}"#,
                r#"{"data":{"first":{"id":1}}}"#,
                r#"{"data":{"0":{"id":1}}}"#,
                "null",
                "1",
            ];
            for body in bodies {
                // Return valid JSON with an invalid item structure.
                let http = fake().with("*", client::response().body(body));
                let users = client::get(API_URL)
                    .paginate(PaginationOptions::default())
                    .unwrap();

                // Reject the structure rather than returning an empty page.
                assert!(matches!(
                    users.iter().try_next().await,
                    Err(Error::InvalidItems(_))
                ));
                http.assert_sent_count(1);
            }
        })
        .await;
}

/// Confirm a later HTTP error never becomes normal termination.
#[tokio::test]
async fn a_later_page_error_is_not_treated_as_termination() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply a populated page before an HTTP error.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[1,2]}))
                    .push(client::response().status(500)),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();
            let mut items = users.iter();

            // Yield the previous items before the terminal status error.
            assert_eq!(items.try_next().await.unwrap(), Some(json!(1)));
            assert_eq!(items.try_next().await.unwrap(), Some(json!(2)));
            assert!(matches!(
                items.try_next().await,
                Err(Error::Request(ClientError::Status(_)))
            ));
            assert_eq!(items.try_next().await.unwrap(), None);
            http.assert_sent_count(2);
        })
        .await;
}

/// Confirm later item validation failures stop after previously yielded items.
#[tokio::test]
async fn later_page_item_validation_is_not_treated_as_termination() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Return one valid page and an invalid terminal item path.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[1]}))
                    .push(json!({"data":null})),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();
            let mut items = users.iter();

            // Yield the first item and report the invalid path once.
            assert_eq!(items.try_next().await.unwrap(), Some(json!(1)));
            assert!(matches!(
                items.try_next().await,
                Err(Error::InvalidItems(_))
            ));
            assert_eq!(items.try_next().await.unwrap(), None);
            http.assert_sent_count(2);
        })
        .await;
}

/// Confirm connection failures propagate through Laravel's error type.
#[tokio::test]
async fn connection_failures_propagate() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Simulate a connection failure through Laravel's fake.
            let http = fake().with("*", client::failed_connection());
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();

            // Require the native connection error after one request.
            assert!(matches!(
                users.iter().try_next().await,
                Err(Error::Request(ClientError::Connection(_)))
            ));
            http.assert_sent_count(1);
        })
        .await;
}

/// Confirm an unfollowed redirect fails response validation.
#[tokio::test]
async fn unsuccessful_redirect_response_is_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply a redirect with an otherwise valid JSON page.
            let http = fake().with("*", client::response().status(302).json(json!({"data":[]})));
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();

            // Reject the status while retaining the response.
            let error = users.iter().try_next().await.unwrap_err();
            assert!(matches!(error, Error::UnsuccessfulStatus(_)));
            assert_eq!(error.response().unwrap().status(), 302);
            http.assert_sent_count(1);
        })
        .await;
}

/// Confirm a successful status still requires a JSON body.
#[tokio::test]
async fn empty_successful_response_is_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Return an HTTP 204 response with no body.
            let http = fake().with("*", client::response().status(204));
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();

            // Report JSON validation failure after one request.
            assert!(matches!(
                users.iter().try_next().await,
                Err(Error::InvalidJson(_))
            ));
            http.assert_sent_count(1);
        })
        .await;
}
