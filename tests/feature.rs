// Group the feature tests by their public behavior.
#[path = "feature/cursor_pagination.rs"]
mod cursor_pagination;
#[path = "feature/lazy_execution.rs"]
mod lazy_execution;
#[path = "feature/link_header_pagination.rs"]
mod link_header_pagination;
#[path = "feature/next_link_pagination.rs"]
mod next_link_pagination;
#[path = "feature/page_limit.rs"]
mod page_limit;
#[path = "feature/page_pagination.rs"]
mod page_pagination;
#[path = "feature/public_api.rs"]
mod public_api;
#[path = "feature/request_compatibility.rs"]
mod request_compatibility;
#[path = "feature/response_handling.rs"]
mod response_handling;

// Import Laravel's application and fake response support.
use laravel::{
    Application,
    config::Env,
    http::client::{self, HttpFake},
};

// Share an endpoint across the fake requests.
const API_URL: &str = "https://api.example.test/users";

/// Create an isolated Laravel application for HTTP fakes.
fn app() -> Application {
    // Prevent application settings from leaking between tests.
    Application::configure()
        .replace_env(Env::default())
        .create()
}

/// Install a fake that rejects unmatched HTTP requests.
fn fake() -> HttpFake {
    // Prevent feature tests from sending stray requests.
    client::fake().prevent_stray_requests()
}

/// Compare the requested URLs in their original order.
fn assert_urls(http: &HttpFake, expected: &[&str]) {
    // Include every request recorded by Laravel.
    let sent = http.sent();
    let urls: Vec<_> = sent.iter().map(|request| request.url()).collect();
    assert_eq!(urls, expected);
}
