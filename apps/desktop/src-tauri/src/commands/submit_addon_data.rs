use serde::Serialize;
use std::{future::Future, time::Duration};

pub(crate) const WOWTHING_UPLOAD_ENDPOINT: &str = "https://wowthing.org/api/upload/";
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REQUEST_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const UPLOAD_BYTES_PER_SECOND: usize = 64 * 1024;

#[derive(Serialize)]
struct UploadPayload<'a> {
    #[serde(rename = "apiKey")]
    api_key: &'a str,
    #[serde(rename = "luaFile")]
    lua_file: &'a str,
}

pub(crate) fn http_client() -> Result<reqwest::Client, String> {
    upload_client_builder()
        .https_only(true)
        .build()
        .map_err(|e| e.to_string())
}

fn upload_client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(DEFAULT_REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
}

/// Legacy IPC also enters the same queue; it cannot start a concurrent upload.
#[tauri::command]
pub fn submit_addon_data(
    service: tauri::State<'_, crate::sync_service::SyncService>,
    file_path: String,
) -> Result<String, String> {
    service.enqueue_file(file_path)?;
    Ok("Upload queued".into())
}
pub(crate) async fn upload_file(
    api_key: &str,
    endpoint: &str,
    client: &reqwest::Client,
    root: &crate::collector_fs::ApprovedRoot,
    file_path: &std::path::Path,
) -> Result<String, UploadFailure> {
    let bytes = root.read(file_path).map_err(UploadFailure::local)?;
    let lua_contents = String::from_utf8(bytes)
        .map_err(|_| UploadFailure::local("Collector is not valid UTF-8".into()))?;
    submit_addon_data_internal(client, endpoint, api_key, &lua_contents).await
}
#[derive(Debug)]
pub(crate) struct UploadFailure {
    pub message: String,
    pub retry_after: Option<Duration>,
    pub temporary: bool,
}
impl UploadFailure {
    fn local(message: String) -> Self {
        Self {
            message,
            retry_after: None,
            temporary: false,
        }
    }
}
fn temporary_transport(
    timeout: bool,
    connect: bool,
    request: bool,
    body: bool,
    builder: bool,
) -> bool {
    !builder && (timeout || connect || request || body)
}
pub(crate) fn temporary_status(status: u16) -> bool {
    (500..=599).contains(&status) || status == 429 || status == 408
}
fn retry_after(value: &str) -> Option<Duration> {
    value
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
        .or_else(|| {
            httpdate::parse_http_date(value)
                .ok()?
                .duration_since(std::time::SystemTime::now())
                .ok()
        })
}
pub(crate) async fn retry_upload<F, Fut, S, Sleep>(
    mut request: F,
    mut sleep: S,
) -> Result<String, UploadFailure>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<String, UploadFailure>>,
    S: FnMut(Duration) -> Sleep,
    Sleep: Future<Output = ()>,
{
    for attempt in 0..3 {
        match request().await {
            Ok(value) => return Ok(value),
            Err(error)
                if error.temporary
                    && attempt < 2
                    && error
                        .retry_after
                        .is_none_or(|delay| delay <= Duration::from_secs(30)) =>
            {
                sleep(
                    error
                        .retry_after
                        .unwrap_or(Duration::from_secs(1 << attempt)),
                )
                .await
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!("bounded attempts return")
}
fn upload_request(
    client: &reqwest::Client,
    endpoint: &str,
    api_key: &str,
    lua_file: &str,
) -> Result<reqwest::Request, reqwest::Error> {
    let mut request = client
        .post(endpoint)
        .json(&UploadPayload { api_key, lua_file })
        .header("User-Agent", "WoWthing Sync - Tauri")
        .build()?;
    if let Some(body) = request.body().and_then(reqwest::Body::as_bytes) {
        let deadline = upload_deadline(body.len());
        // Keep the client default for small requests, including fixture clients.
        if deadline > DEFAULT_REQUEST_TIMEOUT {
            *request.timeout_mut() = Some(deadline);
        }
    }
    Ok(request)
}

fn upload_deadline(body_bytes: usize) -> Duration {
    // Reqwest's read timeout also runs while waiting for response headers.
    // Budget the whole request using the encoded body size instead.
    Duration::from_secs(body_bytes.div_ceil(UPLOAD_BYTES_PER_SECOND) as u64)
        .clamp(DEFAULT_REQUEST_TIMEOUT, MAX_REQUEST_TIMEOUT)
}
pub(crate) async fn submit_addon_data_internal(
    client: &reqwest::Client,
    endpoint: &str,
    api_key: &str,
    lua_file: &str,
) -> Result<String, UploadFailure> {
    retry_upload(
        || async {
            let request =
                upload_request(client, endpoint, api_key, lua_file).map_err(|_| UploadFailure {
                    temporary: false,
                    message: "Invalid upload endpoint".into(),
                    retry_after: None,
                })?;
            let response = client
                .execute(request)
                .await
                .map_err(|error| UploadFailure {
                    temporary: temporary_transport(
                        error.is_timeout(),
                        error.is_connect(),
                        error.is_request(),
                        error.is_body(),
                        error.is_builder(),
                    ),
                    message: "Could not reach WoWthing. Try again later.".into(),
                    retry_after: None,
                })?;
            let status = response.status();
            if status.is_success() {
                // API response bodies may contain user data; do not put them in status/logs.
                Ok("Sync completed".into())
            } else if status.is_redirection() {
                Err(UploadFailure {
                    message: "WoWthing returned an unexpected redirect.".into(),
                    temporary: false,
                    retry_after: None,
                })
            } else {
                Err(UploadFailure {
                    message: format!(
                        "WoWthing rejected the upload (HTTP {}).{}",
                        status.as_u16(),
                        if status.as_u16() == 401 || status.as_u16() == 403 {
                            " Check your API key in Settings."
                        } else {
                            ""
                        }
                    ),
                    temporary: temporary_status(status.as_u16()),
                    retry_after: response
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(retry_after),
                })
            }
        },
        tokio::time::sleep,
    )
    .await
}
#[cfg(test)]
mod retry_tests {
    use super::*;
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    #[tokio::test]
    async fn upload_redirects_fail_without_following_or_retrying() {
        let client = upload_client_builder().no_proxy().build().unwrap();

        for status in [301, 302, 307, 308] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("http://{}/upload/", listener.local_addr().unwrap());
            let mut requests = Vec::new();

            let serve = async {
                loop {
                    let (stream, _) = listener.accept().await.unwrap();
                    let mut stream = BufReader::new(stream);
                    let mut request_line = String::new();
                    stream.read_line(&mut request_line).await.unwrap();
                    requests.push(request_line);

                    let mut content_length = 0;
                    loop {
                        let mut header = String::new();
                        assert_ne!(stream.read_line(&mut header).await.unwrap(), 0);
                        if header == "\r\n" {
                            break;
                        }
                        if let Some(length) =
                            header.to_ascii_lowercase().strip_prefix("content-length:")
                        {
                            content_length = length.trim().parse().unwrap();
                        }
                    }
                    stream
                        .read_exact(&mut vec![0; content_length])
                        .await
                        .unwrap();

                    let reply = if requests.len() == 1 {
                        format!("HTTP/1.1 {status} Redirect\r\nLocation: /redirect-target\r\nRetry-After: 0\r\n")
                    } else {
                        "HTTP/1.1 200 OK\r\n".into()
                    };
                    stream
                        .write_all(
                            format!("{reply}Content-Length: 0\r\nConnection: close\r\n\r\n")
                                .as_bytes(),
                        )
                        .await
                        .unwrap();
                    stream.shutdown().await.unwrap();
                }
            };
            let result = tokio::time::timeout(Duration::from_secs(5), async {
                tokio::select! {
                    result = submit_addon_data_internal(&client, &endpoint, "test", "lua") => result,
                    _ = serve => unreachable!("fixture serves until the upload resolves"),
                }
            })
            .await
            .expect("upload should resolve against the loopback server");

            assert_eq!(requests, ["POST /upload/ HTTP/1.1\r\n"], "HTTP {status}");
            let failure = result.unwrap_err();
            assert_eq!(
                failure.message, "WoWthing returned an unexpected redirect.",
                "HTTP {status}"
            );
            // Permanent, so the worker's retry queue does not re-send it either.
            assert!(!failure.temporary, "HTTP {status}");
        }
    }

    #[tokio::test]
    async fn production_upload_client_requires_https() {
        let client = http_client().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/upload/", listener.local_addr().unwrap());
        let request = upload_request(&client, &endpoint, "test", "lua").unwrap();

        tokio::select! {
            result = client.execute(request) => assert!(result.unwrap_err().is_builder()),
            _ = listener.accept() => panic!("production client connected over HTTP"),
        }
    }

    #[tokio::test]
    async fn retries_temporary_failures_with_bounded_backoff() {
        let mut attempts = 0;
        let mut delays = Vec::new();
        let result = retry_upload(
            || {
                attempts += 1;
                std::future::ready(if attempts == 3 {
                    Ok("ok".into())
                } else {
                    Err(UploadFailure {
                        message: "busy".into(),
                        temporary: true,
                        retry_after: None,
                    })
                })
            },
            |duration| {
                delays.push(duration);
                std::future::ready(())
            },
        )
        .await;
        assert_eq!(result.unwrap(), "ok");
        assert_eq!(attempts, 3);
        assert_eq!(delays, [Duration::from_secs(1), Duration::from_secs(2)]);
    }
    #[tokio::test]
    async fn permanent_failures_are_not_retried_and_temporary_failures_are_bounded() {
        for temporary in [false, true] {
            let mut attempts = 0;
            let result = retry_upload(
                || {
                    attempts += 1;
                    std::future::ready(Err(UploadFailure {
                        message: "failure".into(),
                        temporary,
                        retry_after: Some(Duration::from_secs(2)),
                    }))
                },
                |_| std::future::ready(()),
            )
            .await;
            assert!(result.is_err());
            assert_eq!(attempts, if temporary { 3 } else { 1 });
        }
    }
    #[tokio::test]
    async fn does_not_retry_before_a_long_server_retry_after() {
        let mut attempts = 0;
        let result = retry_upload(
            || {
                attempts += 1;
                std::future::ready(Err(UploadFailure {
                    temporary: true,
                    message: "retry later".into(),
                    retry_after: Some(Duration::from_secs(3600)),
                }))
            },
            |_| async { panic!("must not sleep/retry sooner than requested") },
        )
        .await;
        let failure = result.unwrap_err();
        assert!(failure.temporary);
        assert_eq!(failure.retry_after, Some(Duration::from_secs(3600)));
        assert_eq!(attempts, 1);
    }
    #[test]
    fn transport_resets_are_temporary_but_request_build_failures_are_not() {
        assert!(temporary_transport(false, false, true, false, false));
        assert!(temporary_transport(false, false, false, true, false));
        assert!(!temporary_transport(false, false, true, false, true));
        let builder_error =
            upload_request(&reqwest::Client::new(), "http://[", "test", "lua").unwrap_err();
        assert!(!temporary_transport(
            builder_error.is_timeout(),
            builder_error.is_connect(),
            builder_error.is_request(),
            builder_error.is_body(),
            builder_error.is_builder()
        ));
    }
    #[test]
    fn payload_and_http_classification_are_stable() {
        assert_eq!(
            serde_json::to_value(UploadPayload {
                api_key: "test",
                lua_file: "lua"
            })
            .unwrap(),
            serde_json::json!({ "apiKey": "test", "luaFile": "lua" })
        );
        let request = upload_request(
            &reqwest::Client::new(),
            "https://example.invalid/upload/",
            "test",
            "lua",
        )
        .unwrap();
        assert_eq!(request.method(), reqwest::Method::POST);
        assert_eq!(request.url().as_str(), "https://example.invalid/upload/");
        assert_eq!(request.headers()["user-agent"], "WoWthing Sync - Tauri");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(
                request.body().unwrap().as_bytes().unwrap()
            )
            .unwrap(),
            serde_json::json!({ "apiKey": "test", "luaFile": "lua" })
        );
        for status in [400, 401, 403, 404, 422] {
            assert!(!temporary_status(status));
        }
        for status in [408, 429, 500, 502, 503] {
            assert!(temporary_status(status));
        }
    }
    #[test]
    fn bounds_server_retry_after_and_supports_http_dates() {
        assert_eq!(retry_after("99999"), Some(Duration::from_secs(99999)));
        assert_eq!(retry_after("2"), Some(Duration::from_secs(2)));
        assert!(retry_after(&httpdate::fmt_http_date(
            std::time::SystemTime::now() + Duration::from_secs(5)
        ))
        .is_some());
        assert!(retry_after("garbage").is_none());
    }
}

#[cfg(test)]
mod timeout_tests {
    use super::*;
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    const TEST_CLIENT_TIMEOUT: Duration = Duration::from_millis(250);
    const TEST_LIMIT: Duration = Duration::from_secs(5);

    fn test_client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .timeout(TEST_CLIENT_TIMEOUT)
            .build()
            .unwrap()
    }

    #[tokio::test]
    async fn large_upload_survives_a_slow_body_read() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/upload/", listener.local_addr().unwrap());
        let client = test_client();
        let lua = "a".repeat(4 * 1024 * 1024);
        let request = upload_request(&client, &endpoint, "test", &lua).unwrap();
        let body_size = request.body().unwrap().as_bytes().unwrap().len() as u64;
        assert!(request.timeout().copied().unwrap() > DEFAULT_REQUEST_TIMEOUT);

        let server = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(stream);
            loop {
                let mut line = String::new();
                assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
            }
            // Make the upload outlast the injected client-wide deadline.
            tokio::time::sleep(TEST_CLIENT_TIMEOUT * 2).await;
            let bytes_read =
                tokio::io::copy(&mut (&mut stream).take(body_size), &mut tokio::io::sink())
                    .await
                    .unwrap();
            assert_eq!(bytes_read, body_size);
            stream
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
        };
        let (response, ()) = tokio::time::timeout(TEST_LIMIT, async {
            tokio::join!(client.execute(request), server)
        })
        .await
        .unwrap();
        assert_eq!(response.unwrap().status(), reqwest::StatusCode::OK);
    }

    #[tokio::test]
    async fn server_that_never_responds_times_out() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/upload/", listener.local_addr().unwrap());
        let client = test_client();
        let request = upload_request(&client, &endpoint, "test", "lua").unwrap();
        assert_eq!(request.timeout(), None);

        // Hold the accepted socket open without sending an HTTP response.
        let (result, accepted) = tokio::time::timeout(TEST_LIMIT, async {
            tokio::join!(client.execute(request), listener.accept())
        })
        .await
        .unwrap();
        assert!(accepted.is_ok());
        assert!(result.unwrap_err().is_timeout());
    }

    #[test]
    fn deadline_uses_encoded_size_and_is_capped() {
        assert_eq!(upload_deadline(1), DEFAULT_REQUEST_TIMEOUT);
        assert_eq!(upload_deadline(32 * 1024 * 1024), Duration::from_secs(512));
        assert_eq!(upload_deadline(192 * 1024 * 1024), MAX_REQUEST_TIMEOUT);
    }
}
