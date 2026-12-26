//! A yes/no question to the loaded model, answered with how likely yes is.
//!
//! One token under a grammar, so it takes a fraction of a second. The
//! probability matters: a small model says no to a search it half thinks it needs.
use std::time::Duration;

use serde_json::{json, Value};

/// A question is one token long. Longer than this and the server is busy.
const TIMEOUT: Duration = Duration::from_secs(10);

pub fn yes_probability(request: &Value) -> Result<f64, String> {
    let text = |key: &str| request.get(key).and_then(Value::as_str);
    let (host, port) = crate::local::loopback_base(text("url").unwrap_or(""))?;
    let mut body = json!({
        "messages": [
            { "role": "system", "content": text("question").unwrap_or("") },
            { "role": "user", "content": format!("Message: {}", text("message").unwrap_or("")) }
        ],
        "temperature": 0,
        "max_tokens": 1,
        "grammar": "root ::= \"yes\" | \"no\"",
        "logprobs": true,
        "top_logprobs": 10,
        "chat_template_kwargs": { "enable_thinking": false }
    });
    if let Some(model) = text("model") {
        body["model"] = json!(model);
    }
    let client = reqwest::blocking::Client::builder().timeout(TIMEOUT).no_proxy().build().map_err(|e| e.to_string())?;
    let mut post = client.post(format!("http://{host}:{port}/v1/chat/completions")).json(&body);
    if let Some(key) = text("apiKey").filter(|key| !key.is_empty()) {
        post = post.bearer_auth(key);
    }
    let answer: Value = post.send().and_then(|r| r.error_for_status()).and_then(|r| r.json()).map_err(|e| e.to_string())?;
    read(&answer).ok_or_else(|| "The model did not answer yes or no.".to_string())
}

/// How likely yes is against no, or the word itself when no probabilities came.
fn read(answer: &Value) -> Option<f64> {
    let choice = answer.pointer("/choices/0")?;
    let tokens = choice.pointer("/logprobs/content/0/top_logprobs").and_then(Value::as_array).cloned().unwrap_or_default();
    let sum = |word: &str| -> f64 {
        tokens
            .iter()
            .filter(|t| t["token"].as_str().is_some_and(|token| token.trim().eq_ignore_ascii_case(word)))
            .filter_map(|t| t["logprob"].as_f64())
            .map(f64::exp)
            .sum()
    };
    let (yes, no) = (sum("yes"), sum("no"));
    if yes + no > 0.0 {
        return Some(yes / (yes + no));
    }
    match choice.pointer("/message/content")?.as_str()?.trim() {
        "yes" => Some(1.0),
        "no" => Some(0.0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_how_likely_yes_is() {
        let with = |top: Value, content: &str| json!({ "choices": [{ "message": { "content": content }, "logprobs": { "content": [{ "top_logprobs": top }] } }] });
        let top = json!([{ "token": "no", "logprob": -0.5108 }, { "token": "Yes", "logprob": -1.6094 }, { "token": " yes", "logprob": -1.6094 }, { "token": "maybe", "logprob": -0.1 }]);
        assert!((read(&with(top, "no")).unwrap() - 0.4).abs() < 0.001);
        assert_eq!(read(&with(json!([]), "yes")), Some(1.0));
        assert_eq!(read(&with(json!([]), "perhaps")), None);
        assert_eq!(read(&json!({})), None);
    }

    #[test]
    fn only_this_computer_is_asked() {
        assert!(yes_probability(&json!({ "url": "http://example.com:80" })).is_err());
    }
}
