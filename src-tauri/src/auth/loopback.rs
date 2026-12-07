use crate::error::{AppError, AppResult};
use std::collections::HashMap;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

/// How long sign-in waits for the browser to come back.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

const PAGE_OK: &str = "<!doctype html><meta charset=\"utf-8\"><title>Signed in</title>\
<body style=\"font-family:sans-serif\"><h2>Signed in</h2><p>You can close this tab and return to Meeting Assistant.</p></body>";
const PAGE_FAIL: &str = "<!doctype html><meta charset=\"utf-8\"><title>Sign-in failed</title>\
<body style=\"font-family:sans-serif\"><h2>Sign-in failed</h2><p>You can close this tab and try again in Meeting Assistant.</p></body>";

async fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let msg = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(msg.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// Reads the request line's target (path and query) from the stream.
async fn read_target(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while buf.len() < 8192 && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk))
            .await
            .ok()?
            .ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8_lossy(&buf);
    let line = text.lines().next()?;
    let mut parts = line.split_whitespace();
    (parts.next()? == "GET").then(|| parts.next().map(str::to_string))?
}

/// Accepts requests on `listener` until the browser redirects back with a
/// `code` (or `error`), or `timeout` passes. Unrelated requests get a 404.
pub async fn wait_for_code(
    listener: TcpListener,
    expected_state: &str,
    timeout: Duration,
) -> AppResult<String> {
    let run = async {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                continue;
            };
            let Some(target) = read_target(&mut stream).await else {
                respond(&mut stream, "400 Bad Request", PAGE_FAIL).await;
                continue;
            };
            let Ok(url) = Url::parse("http://localhost").and_then(|b| b.join(&target)) else {
                respond(&mut stream, "400 Bad Request", PAGE_FAIL).await;
                continue;
            };
            let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
            if let Some(err) = q.get("error") {
                respond(&mut stream, "200 OK", PAGE_FAIL).await;
                let msg = q.get("error_description").unwrap_or(err);
                return Err(AppError::Auth(msg.clone()));
            }
            if !q.contains_key("code") && !q.contains_key("state") {
                respond(&mut stream, "404 Not Found", PAGE_FAIL).await;
                continue;
            }
            if q.get("state").map(String::as_str) != Some(expected_state) {
                respond(&mut stream, "400 Bad Request", PAGE_FAIL).await;
                return Err(AppError::Auth("state mismatch".into()));
            }
            return match q.get("code") {
                Some(code) if !code.is_empty() => {
                    respond(&mut stream, "200 OK", PAGE_OK).await;
                    Ok(code.clone())
                }
                _ => {
                    respond(&mut stream, "400 Bad Request", PAGE_FAIL).await;
                    Err(AppError::Auth("sign-in returned no code".into()))
                }
            };
        }
    };
    tokio::time::timeout(timeout, run)
        .await
        .unwrap_or_else(|_| Err(AppError::Auth("Sign-in timed out".into())))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn start(
        state: &'static str,
        timeout: Duration,
    ) -> (u16, tokio::task::JoinHandle<AppResult<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let h = tokio::spawn(async move { wait_for_code(listener, state, timeout).await });
        (port, h)
    }

    #[tokio::test]
    async fn returns_code_on_matching_state() {
        let (port, h) = start("s1", Duration::from_secs(5)).await;
        let resp = reqwest::get(format!("http://127.0.0.1:{port}/?code=abc&state=s1"))
            .await
            .unwrap();
        assert!(
            resp.text()
                .await
                .unwrap()
                .contains("You can close this tab")
        );
        assert_eq!(h.await.unwrap().unwrap(), "abc");
    }

    #[tokio::test]
    async fn rejects_state_mismatch() {
        let (port, h) = start("s1", Duration::from_secs(5)).await;
        let _ = reqwest::get(format!("http://127.0.0.1:{port}/?code=abc&state=evil")).await;
        assert_eq!(
            h.await.unwrap(),
            Err(AppError::Auth("state mismatch".into()))
        );
    }

    #[tokio::test]
    async fn surfaces_error_description() {
        let (port, h) = start("s1", Duration::from_secs(5)).await;
        let _ = reqwest::get(format!(
            "http://127.0.0.1:{port}/?error=access_denied&error_description=User%20cancelled&state=s1"
        ))
        .await;
        assert_eq!(
            h.await.unwrap(),
            Err(AppError::Auth("User cancelled".into()))
        );
    }

    #[tokio::test]
    async fn ignores_unrelated_requests_until_callback() {
        let (port, h) = start("s1", Duration::from_secs(5)).await;
        let r = reqwest::get(format!("http://127.0.0.1:{port}/favicon.ico"))
            .await
            .unwrap();
        assert_eq!(r.status(), 404);
        let _ = reqwest::get(format!("http://127.0.0.1:{port}/?code=xyz&state=s1")).await;
        assert_eq!(h.await.unwrap().unwrap(), "xyz");
    }

    #[tokio::test]
    async fn times_out() {
        let (_port, h) = start("s1", Duration::from_millis(100)).await;
        assert!(matches!(h.await.unwrap(), Err(AppError::Auth(m)) if m.contains("timed out")));
    }
}
