//! 登入恢復的 e2e：既有 context 以 storageState 檔重新寫入 cookies 後，
//! 頁面看得到該 cookie（對應 `restore_storage_state_cookies`）。
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::thread;

use serde_json::json;

use crate::browser::cdp::context::BrowserAdapter;
use crate::browser::cdp::launcher::BrowserLauncher;
use crate::browser::cdp::page::WaitUntil;

/// 迷你 HTTP server：每個請求回固定 HTML（`connection: close`）。
fn spawn_html_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            thread::spawn(move || {
                let mut buffer = [0u8; 4096];
                let mut request = String::new();
                while !request.contains("\r\n\r\n") {
                    match stream.read(&mut buffer) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => request.push_str(&String::from_utf8_lossy(&buffer[..n])),
                    }
                }
                let body = "<!doctype html><title>ok</title>";
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    port
}

#[tokio::test]
#[ignore = "需要 CHROME_PATH"]
async fn restore_storage_state_cookies_rewrites_cookies_into_live_context() {
    let port = spawn_html_server();
    let url = format!("http://127.0.0.1:{port}/");
    let directory = tempfile::tempdir().unwrap();
    let state_path = directory.path().join("storage-state.json");
    std::fs::write(
        &state_path,
        json!({
            "cookies": [{
                "name": "auth-token",
                "value": "restored-token",
                "domain": "127.0.0.1",
                "path": "/",
                "expires": -1,
                "httpOnly": false,
                "secure": false,
                "sameSite": "Lax"
            }],
            "origins": []
        })
        .to_string(),
    )
    .unwrap();

    let launched = BrowserLauncher::new().launch().await.unwrap();
    let browser = BrowserAdapter::new(launched);
    let context = browser.new_context(None, (1280, 720)).await.unwrap();
    let page = context.new_page().await.unwrap();
    let page = std::sync::Arc::clone(&page.shared);

    page.goto(&url, WaitUntil::Load).await.unwrap();
    let before = page.evaluate("document.cookie".to_string()).await.unwrap();
    assert_eq!(before["value"], json!(""));

    context
        .restore_storage_state_cookies(&state_path)
        .await
        .unwrap();
    page.goto(&url, WaitUntil::Load).await.unwrap();
    let after = page.evaluate("document.cookie".to_string()).await.unwrap();
    assert_eq!(after["value"], json!("auth-token=restored-token"));

    browser.close().await;
}
