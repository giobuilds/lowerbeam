//! How much a model thinks before it answers, when the person chose it.
//!
//! A model whose chat template knows the level is given it. Any other that
//! thinks gets a limit in tokens. llama.cpp's own chat app does the same, and
//! the limits are the ones it uses.

use serde_json::{json, Value};

/// The setting and its values. Auto leaves it to the model and its launch.
pub const CHOICE: &str = "reasoningEffort";
pub const EFFORTS: &[&str] = &["auto", "low", "medium", "high"];

/// What is in the chat template of a model that thinks. llama.cpp knows
/// whether a model does, but does not say so over HTTP.
const SIGNS: &[&str] = &["enable_thinking", "reasoning_effort", "thinking_budget", "if thinking", "think>", "<thinking>", "[THINK]"];

/// The levels a model knows, from what the server says about it. None when it does not think.
pub fn levels(props: &Value) -> Option<Vec<String>> {
    let known = props.pointer("/chat_template_caps/reasoning_effort_levels").and_then(Value::as_array);
    let levels: Vec<String> = known.into_iter().flatten().filter_map(Value::as_str).filter(|level| *level != "none").map(str::to_string).collect();
    let template = props["chat_template"].as_str().unwrap_or("");
    (!levels.is_empty() || SIGNS.iter().any(|sign| template.contains(sign))).then_some(levels)
}

/// What was chosen, for the model that answers.
#[derive(Clone, Debug, Default)]
pub struct Effort {
    pub choice: String,
    pub levels: Option<Vec<String>>,
}

impl Effort {
    pub fn new(settings: &Value, levels: Option<Vec<String>>) -> Self {
        Self { choice: settings[CHOICE].as_str().unwrap_or("").into(), levels }
    }

    /// Put it in a request. Nothing for Auto, or for a model that does not think.
    pub fn ask(&self, body: &mut Value) {
        let Some(levels) = &self.levels else { return };
        let tokens = match self.choice.as_str() {
            "low" => 512,
            "medium" => 2048,
            "high" => 8192,
            _ => return,
        };
        body["chat_template_kwargs"] = json!({ "enable_thinking": true });
        if levels.contains(&self.choice) {
            body["chat_template_kwargs"]["reasoning_effort"] = json!(self.choice);
        } else {
            body["thinking_budget_tokens"] = json!(tokens);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(choice: &str, levels: Option<&[&str]>) -> Value {
        let mut body = json!({});
        Effort { choice: choice.into(), levels: levels.map(|all| all.iter().map(|level| level.to_string()).collect()) }.ask(&mut body);
        body
    }

    #[test]
    fn a_model_that_knows_the_level_is_given_it_and_another_a_limit() {
        assert_eq!(asked("low", Some(&["low", "high"])), json!({ "chat_template_kwargs": { "enable_thinking": true, "reasoning_effort": "low" } }));
        assert_eq!(asked("medium", Some(&["low", "high"])), json!({ "chat_template_kwargs": { "enable_thinking": true }, "thinking_budget_tokens": 2048 }));
        let limits = ["low", "medium", "high"].map(|choice| asked(choice, Some(&[]))["thinking_budget_tokens"].clone());
        assert_eq!(limits, [json!(512), json!(2048), json!(8192)]);
    }

    #[test]
    fn auto_and_a_model_that_does_not_think_add_nothing() {
        for (choice, levels) in [("auto", Some(&["low"][..])), ("", Some(&[][..])), ("high", None)] {
            assert_eq!(asked(choice, levels), json!({}), "{choice}");
        }
    }

    #[test]
    fn what_a_model_can_do_is_read_from_its_template() {
        let of = |template: &str, known: Value| levels(&json!({ "chat_template": template, "chat_template_caps": { "reasoning_effort_levels": known } }));
        assert_eq!(of("{% if enable_thinking is false %}<think>\n\n</think>{% endif %}", json!([])), Some(vec![]));
        assert_eq!(of("{{ reasoning_strength }}", json!(["none", "low", "max"])), Some(vec!["low".into(), "max".into()]));
        // Takes the thoughts out of earlier answers, so there are some.
        assert_eq!(of("{{ content.split('</think>')[-1] }}", json!([])), Some(vec![]));
        assert_eq!(of("{{ message.reasoning_content }} Document your reasoning.", json!(["none"])), None);
        // An older llama.cpp names no levels, and a model still loading has no template.
        assert_eq!(levels(&json!({ "chat_template": "<think>" })), Some(vec![]));
        assert_eq!(levels(&json!({ "default_generation_settings": { "n_ctx": 0 } })), None);
    }
}
