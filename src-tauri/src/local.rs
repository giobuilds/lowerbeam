//! Loopback HTTP to llama-server. Only `127.0.0.1`, `::1` and `localhost` are contacted.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub fn is_loopback_host(host: &str) -> bool {
    let host = host.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    host == "127.0.0.1" || host == "::1" || host == "localhost" || host.starts_with("127.")
}

/// Parse `http://host:port` and refuse anything that is not loopback HTTP.
pub fn loopback_base(url: &str) -> Result<(String, u16), String> {
    let parsed = url::Url::parse(url).map_err(|_| "The server URL is not a URL.".to_string())?;
    if parsed.scheme() != "http" {
        return Err("llama-server is contacted over HTTP on this computer only.".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("The server URL must not contain credentials.".into());
    }
    let host = parsed.host_str().unwrap_or("");
    if !is_loopback_host(host) {
        return Err("llama-server is contacted on this computer only.".into());
    }
    let port = parsed.port().ok_or_else(|| "The server URL has no port.".to_string())?;
    Ok((host.to_string(), port))
}

pub fn http_get(base: &str, path: &str, api_key: Option<&str>, timeout: Duration) -> Result<(u16, String), String> {
    let (host, port) = loopback_base(base)?;
    let addr = format!("{host}:{port}");
    let mut stream = TcpStream::connect_timeout(
        &addr
            .to_socket_addrs()
            .map_err(|e| e.to_string())?
            .next()
            .ok_or_else(|| "could not resolve the local server".to_string())?,
        timeout,
    )
    .map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(timeout)).ok();
    stream.set_write_timeout(Some(timeout)).ok();
    let mut req = format!("GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n");
    if let Some(key) = api_key.filter(|k| !k.is_empty()) {
        req.push_str(&format!("Authorization: Bearer {key}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    split_http(&buf)
}

pub fn http_post_json(
    base: &str,
    path: &str,
    api_key: Option<&str>,
    body: &str,
    timeout: Duration,
) -> Result<(u16, String), String> {
    http_post(base, path, api_key, "application/json", body.as_bytes(), timeout)
}

pub fn http_post(
    base: &str,
    path: &str,
    api_key: Option<&str>,
    content_type: &str,
    body: &[u8],
    timeout: Duration,
) -> Result<(u16, String), String> {
    let (host, port) = loopback_base(base)?;
    let addr = format!("{host}:{port}");
    let mut stream = TcpStream::connect_timeout(
        &addr
            .to_socket_addrs()
            .map_err(|e| e.to_string())?
            .next()
            .ok_or_else(|| "could not resolve the local server".to_string())?,
        timeout,
    )
    .map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(timeout)).ok();
    stream.set_write_timeout(Some(timeout)).ok();
    let mut req = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n",
        body.len()
    );
    if let Some(key) = api_key.filter(|k| !k.is_empty()) {
        req.push_str(&format!("Authorization: Bearer {key}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    stream.write_all(body).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    split_http(&buf)
}

fn split_http(buf: &[u8]) -> Result<(u16, String), String> {
    let end = buf
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| "The server sent a response with no headers.".to_string())?;
    let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| "The server sent a response with no status.".to_string())?;
    let mut body = buf[end + 4..].to_vec();
    // How a router passes on what one of its models answered.
    if head.lines().any(|line| line.starts_with("transfer-encoding:") && line.contains("chunked")) {
        body = crate::chat_stream::decode_chunked(&mut body)?;
    }
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

pub fn probe_health(base_url: &str) -> bool {
    match http_get(base_url, "/health", None, Duration::from_secs(2)) {
        Ok((status, _)) => (200..300).contains(&status),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chunked_reply_is_put_together() {
        let plain = split_http(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi").unwrap();
        assert_eq!(plain, (200, "hi".into()));
        // A character split across two chunks.
        let reply = b"HTTP/1.1 503 Busy\r\nTransfer-Encoding: Chunked\r\n\r\n3\r\nca\xc3\r\n1\r\n\xa9\r\n0\r\n\r\n";
        assert_eq!(split_http(reply).unwrap(), (503, "ca\u{e9}".into()));
        assert!(split_http(b"HTTP/1.1 200 OK").is_err());
    }

    #[test]
    fn refuses_non_loopback_urls() {
        assert!(loopback_base("http://127.0.0.1:8080").is_ok());
        assert!(loopback_base("http://localhost:9").is_ok());
        assert!(loopback_base("https://127.0.0.1:8080").is_err());
        assert!(loopback_base("http://example.com:8080").is_err());
        assert!(loopback_base("http://192.168.1.2:8080").is_err());
        assert!(loopback_base("http://user:pass@127.0.0.1:8080").is_err());
        assert!(!probe_health("http://example.com:9"));
    }
}
