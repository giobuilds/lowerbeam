//! The public list of launch settings and speeds that people share.
//!
//! It is one file in a GitHub repository, fetched when someone asks for a
//! matching profile and at no other time. What of it can be used, and for
//! which computer, the window decides (`sharedProfile.ts`).

use serde_json::{json, Value};
use std::io::Read;
use std::time::Duration;

const LIST: &str = "https://raw.githubusercontent.com/giobuilds/lowerbeam-profiles/main/profiles.json";
/// Room for some ten thousand of them.
const LARGEST: u64 = 8 * 1024 * 1024;

pub fn address() -> String {
    crate::updater::test_address("LOWERBEAM_PROFILES_URL").unwrap_or_else(|| LIST.into())
}

/// The list as it is there. One that does not exist yet is an empty one.
pub fn fetch(url: &str) -> Result<Value, String> {
    let failed = |why: String| format!("The shared profiles could not be loaded: {why}");
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(format!("Lowerbeam/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| failed(e.to_string()))?;
    let response = client.get(url).send().map_err(|e| failed(e.without_url().to_string()))?;
    match response.status().as_u16() {
        404 => return Ok(json!({ "profiles": [] })),
        200..=299 => {}
        code => return Err(failed(format!("GitHub answered with {code}"))),
    }
    let mut body = Vec::new();
    response.take(LARGEST + 1).read_to_end(&mut body).map_err(|e| failed(e.to_string()))?;
    if body.len() as u64 > LARGEST {
        return Err(failed("the list is too large".into()));
    }
    serde_json::from_slice(&body).map_err(|_| failed("GitHub sent something else".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    fn answers(status: &str, body: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let answer = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(answer.as_bytes());
        });
        url
    }

    #[test]
    fn the_list_is_read_and_a_missing_one_is_empty() {
        assert_eq!(fetch(&answers("200 OK", r#"{"schema":1,"profiles":[{"speed":3}]}"#)).unwrap()["profiles"][0]["speed"], 3);
        assert_eq!(fetch(&answers("404 Not Found", "404: Not Found")).unwrap(), json!({ "profiles": [] }));
    }

    #[test]
    fn what_went_wrong_is_said() {
        assert!(fetch(&answers("500 Oops", "")).unwrap_err().ends_with("GitHub answered with 500"));
        assert!(fetch(&answers("200 OK", "<html>")).unwrap_err().ends_with("GitHub sent something else"));
        assert!(fetch(&answers("200 OK", &" ".repeat(LARGEST as usize + 1))).unwrap_err().ends_with("the list is too large"));
    }
}
