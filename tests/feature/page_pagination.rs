//! Verify numbered pages and query parameter replacement.

// Import the client, pagination API, and test helpers.
use laravel::http::client;
use laravel::stream::TryStreamExt;
use laravel_http_paginate::{Paginate, PaginationOptions};
use serde_json::{Value, json};

// Import shared application and assertion helpers.
use super::{API_URL, app, assert_urls, fake};

/// Confirm numbered pages start at one and stop on an empty array.
#[tokio::test]
async fn default_pagination_increments_until_an_empty_page() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply two populated pages and the terminal page.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data": [{"id": 1}, {"id": 2}]}))
                    .push(json!({"data": [{"id": 3}, {"id": 4}]}))
                    .push(json!({"data": []})),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();

            // Preserve item order across all pages.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![
                    json!({"id":1}),
                    json!({"id":2}),
                    json!({"id":3}),
                    json!({"id":4})
                ]
            );

            // Include the terminal discovery request.
            assert_urls(
                &http,
                &[
                    "https://api.example.test/users?page=1",
                    "https://api.example.test/users?page=2",
                    "https://api.example.test/users?page=3",
                ],
            );
        })
        .await;
}

/// Confirm custom page parameters replace earlier values.
#[tokio::test]
async fn custom_page_parameter_preserves_the_original_query() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply a custom item path and a terminal page.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"results": [1]}))
                    .push(json!({"results": []})),
            );

            // Include repeated filters and duplicate page values.
            let query = "filter.name=Ada%20Lovelace&tag=a&tag=b&page_number=9&page_number=10";
            let users = client::get(format!("{API_URL}?{query}"))
                .paginate(
                    PaginationOptions::default()
                        .page("page_number")
                        .items("results"),
                )
                .unwrap();

            // Preserve filters and replace only the page parameter.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1)]
            );
            let first = format!("{API_URL}?filter.name=Ada%20Lovelace&tag=a&tag=b&page_number=1");
            let second = format!("{API_URL}?filter.name=Ada%20Lovelace&tag=a&tag=b&page_number=2");
            assert_urls(&http, &[&first, &second]);
        })
        .await;
}

/// Confirm query defaults do not accumulate across pages.
#[tokio::test]
async fn configured_query_parameters_do_not_accumulate() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply two populated pages and a terminal page.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data": [1]}))
                    .push(json!({"data": [2]}))
                    .push(json!({"data": []})),
            );

            // Configure defaults that overlap the URL and page parameter.
            let users = client::get(format!("{API_URL}?active=yes"))
                .paginate(PaginationOptions::default().query_parameters([
                    ("tenant", "42"),
                    ("page", "99"),
                    ("active", "no"),
                ]))
                .unwrap();

            // Keep the tenant and the URL's active filter on each page.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1), json!(2)]
            );
            assert_urls(
                &http,
                &[
                    "https://api.example.test/users?tenant=42&active=yes&page=1",
                    "https://api.example.test/users?tenant=42&active=yes&page=2",
                    "https://api.example.test/users?tenant=42&active=yes&page=3",
                ],
            );
        })
        .await;
}

/// Confirm raw query defaults preserve repeated values and dotted names.
#[tokio::test]
async fn string_query_options_are_preserved() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply raw query defaults with an existing page value.
            let http = fake().with("*", json!({"data": []}));
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default().query("filter.name=Ada&tag=a&tag=b&page=7"))
                .unwrap();

            // Preserve unrelated query bytes and replace the page value.
            assert!(
                users
                    .iter()
                    .try_collect::<Vec<Value>>()
                    .await
                    .unwrap()
                    .is_empty()
            );
            assert_urls(
                &http,
                &["https://api.example.test/users?filter.name=Ada&tag=a&tag=b&page=1"],
            );
        })
        .await;
}

/// Confirm an empty first page terminates after one request.
#[tokio::test]
async fn empty_first_page_terminates_pagination() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply only the terminal response.
            let http = fake().with("*", client::sequence().push(json!({"data": []})));
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default())
                .unwrap();

            // Return an empty collection without another request.
            assert!(
                users
                    .iter()
                    .try_collect::<Vec<Value>>()
                    .await
                    .unwrap()
                    .is_empty()
            );
            http.assert_sent_count(1);
        })
        .await;
}

/// Confirm nested item paths retain complete JSON objects.
#[tokio::test]
async fn nested_item_paths_use_laravel_dot_notation() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Provide a nested item and an empty terminal array.
            let item = json!({"id": 1, "profile": {"name": "Ada"}});
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"response": {"data": {"items": [item.clone()]}}}))
                    .push(json!({"response": {"data": {"items": []}}})),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default().items("response.data.items"))
                .unwrap();

            // Keep the nested item value and consume both pages.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![item]
            );
            http.assert_sent_count(2);
        })
        .await;
}

/// Confirm Laravel expands base URLs and templates before pagination.
#[tokio::test]
async fn base_url_and_url_parameters_are_preserved() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Configure the base URL, resource template, and URL filter.
            let http = fake().with("*", json!({"data": []}));
            let users = client::base_url("https://api.example.test/v1")
                .get("{resource}?active=yes")
                .url_parameters([("resource", "users")])
                .paginate(PaginationOptions::default())
                .unwrap();

            // Preserve the resolved path when adding the first page number.
            assert!(
                users
                    .iter()
                    .try_collect::<Vec<Value>>()
                    .await
                    .unwrap()
                    .is_empty()
            );
            assert_urls(
                &http,
                &["https://api.example.test/v1/users?active=yes&page=1"],
            );
        })
        .await;
}

/// Confirm wildcard paths retrieve items from named JSON objects.
#[tokio::test]
async fn nested_wildcards_retain_associative_items() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Return named members inside a JSON array.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"groups":[{"members":{"a":{"id":1},"b":{"id":2}}}]}))
                    .push(json!({"groups":[{"members":{"c":{"id":3}}}]}))
                    .push(json!({"groups":[]})),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default().items("groups.*.members.*.id"))
                .unwrap();

            // Retain every selected member before the terminal array.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1), json!(2), json!(3)]
            );
            assert_urls(
                &http,
                &[
                    "https://api.example.test/users?page=1",
                    "https://api.example.test/users?page=2",
                    "https://api.example.test/users?page=3",
                ],
            );
        })
        .await;
}
