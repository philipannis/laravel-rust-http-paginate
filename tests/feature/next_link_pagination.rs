//! Verify JSON next links, relative references, and cycle detection.

// Import the client, pagination API, and test helpers.
use laravel::stream::TryStreamExt;
use laravel::{
    http::client::{self, Client},
    time::ToSpan,
};
use laravel_http_paginate::{Error, Paginate, PaginationOptions};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

// Import shared application and assertion helpers.
use super::{API_URL, app, assert_urls, fake};

/// Confirm absolute next URLs determine the following endpoint.
#[tokio::test]
async fn absolute_next_urls_are_followed() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Return an absolute link to a different path and query.
            let next = "https://api.example.test/v2/users?page=2";
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[1], "links":{"next":next}}))
                    .push(json!({"data":[2], "links":{"next":null}})),
            );
            let users = client::get(format!("{API_URL}?initial=yes"))
                .paginate(PaginationOptions::default().next("links.next"))
                .unwrap();

            // Preserve the API's links and omit the initial-only filter.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1), json!(2)]
            );
            assert_urls(&http, &["https://api.example.test/users?initial=yes", next]);
        })
        .await;
}

/// Confirm relative URI references resolve against the current page.
#[tokio::test]
async fn relative_urls_are_resolved() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Cover query, same-directory, parent, root, network, and fragment links.
            let cases = [
                ("?page=2", "https://api.example.test/users?page=2"),
                ("users?page=2", "https://api.example.test/users?page=2"),
                (
                    "../v2/users?page=2",
                    "https://api.example.test/v2/users?page=2",
                ),
                (
                    "/v2/users?page=2",
                    "https://api.example.test/v2/users?page=2",
                ),
                (
                    "//api.example.test/v2/users?page=2",
                    "https://api.example.test/v2/users?page=2",
                ),
                ("?page=2#results", "https://api.example.test/users?page=2"),
            ];
            for (next, expected) in cases {
                // Supply one continuation page for each URI reference.
                let http = fake().with(
                    "*",
                    client::sequence()
                        .push(json!({"data":[1], "next":next}))
                        .push(json!({"data":[2]})),
                );
                let users = client::get(API_URL)
                    .paginate(PaginationOptions::default().next("next"))
                    .unwrap();

                // Verify the next request uses the resolved reference.
                assert_eq!(
                    users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                    vec![json!(1), json!(2)]
                );
                assert_urls(&http, &[API_URL, expected]);
            }
        })
        .await;
}

/// Confirm each link uses the current request as its base.
#[tokio::test]
async fn each_link_uses_the_current_request_as_its_base() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Move to another directory before following a query-only link.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[1], "next":"/v2/users?page=2"}))
                    .push(json!({"data":[], "next":"../v3/users?page=3"}))
                    .push(json!({"data":[2], "next":"?page=4#ignored"}))
                    .push(json!({"data":[3]})),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default().next("next"))
                .unwrap();

            // Continue through an empty page and follow each new base path.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1), json!(2), json!(3)]
            );
            assert_urls(
                &http,
                &[
                    API_URL,
                    "https://api.example.test/v2/users?page=2",
                    "https://api.example.test/v3/users?page=3",
                    "https://api.example.test/v3/users?page=4",
                ],
            );
        })
        .await;
}

/// Confirm next URLs override configured query defaults.
#[tokio::test]
async fn next_urls_override_configured_query_defaults() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Override the active filter and omit it from a later link.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[1], "next":"?page=2&active=yes"}))
                    .push(json!({"data":[2], "next":"?page=3"}))
                    .push(json!({"data":[3]})),
            );
            let users = client::get(format!("{API_URL}?initial=yes"))
                .paginate(
                    PaginationOptions::default()
                        .next("next")
                        .query("tenant=42&active=no"),
                )
                .unwrap();

            // Apply each link's values and retain non-conflicting defaults.
            assert_eq!(
                users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                vec![json!(1), json!(2), json!(3)]
            );
            assert_urls(
                &http,
                &[
                    "https://api.example.test/users?tenant=42&active=no&initial=yes",
                    "https://api.example.test/users?tenant=42&page=2&active=yes",
                    "https://api.example.test/users?tenant=42&active=no&page=3",
                ],
            );
        })
        .await;
}

/// Confirm missing, null, and blank links terminate traversal.
#[tokio::test]
async fn terminal_links_stop_pagination() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Cover missing metadata, null, empty, and blank links.
            for body in [
                json!({"data":[1]}),
                json!({"data":[1], "links":{"next":null}}),
                json!({"data":[1], "links":{"next":""}}),
                json!({"data":[1], "links":{"next":"  "}}),
            ] {
                // Return a single page with the selected terminal metadata.
                let http = fake().with("*", client::sequence().push(body));
                let users = client::get(API_URL)
                    .paginate(PaginationOptions::default().next("links.next"))
                    .unwrap();

                // Return the item and avoid a discovery request.
                assert_eq!(
                    users.iter().try_collect::<Vec<Value>>().await.unwrap(),
                    vec![json!(1)]
                );
                http.assert_sent_count(1);
            }
        })
        .await;
}

/// Confirm repeated URLs are rejected before another request.
#[tokio::test]
async fn repeated_url_cycles_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Return to the initial URL with a different fragment.
            let http = fake().with(
                "*",
                client::sequence()
                    .push(json!({"data":[1], "next":"?page=2"}))
                    .push(json!({"data":[2], "next":format!("{API_URL}#other")})),
            );
            let users = client::get(API_URL)
                .paginate(PaginationOptions::default().next("next"))
                .unwrap();
            let mut items = users.iter();

            // Detect the cycle after yielding both pages.
            assert_eq!(items.try_next().await.unwrap(), Some(json!(1)));
            assert_eq!(items.try_next().await.unwrap(), Some(json!(2)));
            assert!(matches!(
                items.try_next().await,
                Err(Error::RepeatedNextUrl)
            ));
            http.assert_sent_count(2);
        })
        .await;
}

/// Confirm non-string links fail during consumption.
#[tokio::test]
async fn invalid_next_link_values_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Exercise malformed scalar, array, and object links.
            for next in [
                json!(2),
                json!(false),
                json!({"url":API_URL}),
                json!([API_URL]),
            ] {
                // Include an item before the invalid link.
                let http = fake().with("*", json!({"data":[1], "next":next}));
                let users = client::get(API_URL)
                    .paginate(PaginationOptions::default().next("next"))
                    .unwrap();
                let mut items = users.iter();

                // Yield the item and reject the invalid link.
                assert_eq!(items.try_next().await.unwrap(), Some(json!(1)));
                assert!(matches!(items.try_next().await, Err(Error::InvalidNextUrl)));
                http.assert_sent_count(1);
            }
        })
        .await;
}

/// Confirm relative links resolve against the effective redirect URL.
#[tokio::test]
async fn relative_links_use_the_effective_redirect_url() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Exercise both link modes using a controlled local server.
            for selector in ["next", "header"] {
                // Bind a listener to an available loopback port.
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let origin = format!("http://{}", listener.local_addr().unwrap());

                // Serve the redirect and paginated responses.
                let server = tokio::spawn(async move {
                    // Return a redirect followed by two JSON pages.
                    let headers = concat!("Link: <?page=9>; rel=last\r\n", "Link: <?page=2&filter=a,b;c>; rel=next\r\n");
                    let responses = [
                        ("/start", "302 Found", "Location: /v2/users?page=1\r\n", ""),
                        ("/v2/users?page=1", "200 OK", headers, r#"{"data":[1],"next":"?page=2&filter=a,b;c"}"#),
                        ("/v2/users?page=2&filter=a,b;c", "200 OK", "", r#"{"data":[2]}"#),
                    ];
                    for (path, status, headers, body) in responses {
                        // Read the complete request head from the local connection.
                        let (mut socket, _) = listener.accept().await.unwrap();
                        let mut request = Vec::new();
                        while !request.ends_with(b"\r\n\r\n") {
                            request.push(socket.read_u8().await.unwrap());
                        }

                        // Verify the endpoint and both transport configurations.
                        let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                        assert!(request.starts_with(&format!("get {path} http/1.1")));
                        assert!(request.contains("x-client-transport: client\r\n"));
                        assert!(request.contains("x-request-transport: request\r\n"));

                        // Send the expected status, headers, and body.
                        let response = format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}", body.len());
                        socket.write_all(response.as_bytes()).await.unwrap();
                    }
                });

                // Configure Laravel's shared and per-request transport options.
                let client = Client::new()
                    .connect_timeout(4.seconds())
                    .configure_transport(|transport| {
                        // Apply a client transport header and HTTP version.
                        let mut headers = http::HeaderMap::new();
                        headers.insert("x-client-transport", http::HeaderValue::from_static("client"));
                        transport.http1_only().default_headers(headers)
                    });
                let users = client.get(format!("{origin}/start"))
                    .timeout(10.seconds())
                    .configure_transport(|transport| {
                        // Apply a separate request transport header.
                        let mut headers = http::HeaderMap::new();
                        headers.insert("x-request-transport", http::HeaderValue::from_static("request"));
                        transport.default_headers(headers)
                    })
                    .paginate(PaginationOptions::default().next(selector))
                    .unwrap();

                // Consume both pages and confirm all transfers completed.
                let items = users.iter().try_collect::<Vec<Value>>().await.unwrap();
                assert_eq!(items, vec![json!(1), json!(2)]);
                server.await.unwrap();
            }
        })
        .await;
}

/// Confirm non-HTTP continuation URLs are rejected.
#[tokio::test]
async fn unsupported_next_url_schemes_are_rejected() {
    // Enter an isolated Laravel application scope.
    app()
        .scope(async || {
            // Supply an unsupported next URL to a base-URL request.
            let http = fake().with(
                "*",
                client::sequence().push(json!({"data":[1], "next":"mailto:user@example.test"})),
            );
            let users = client::base_url("https://api.example.test")
                .get("/users")
                .paginate(PaginationOptions::default().next("next"))
                .unwrap();
            let mut items = users.iter();

            // Yield the item and reject the unsupported endpoint.
            assert_eq!(items.try_next().await.unwrap(), Some(json!(1)));
            assert!(matches!(
                items.try_next().await,
                Err(Error::InvalidArgument(_))
            ));
            http.assert_sent_count(1);
        })
        .await;
}
