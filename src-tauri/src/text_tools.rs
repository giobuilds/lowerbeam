//! Tool calls for a model whose chat template has none.
//!
//! The tools are described in the prompt, and a grammar lets the server emit
//! only a fenced call or a final answer. One call per reply. The idea is
//! Goose's tool emulation, Continue's system-message tools and OpenHands'
//! function-call converter; this is a new implementation.

use serde_json::{json, Value};

#[derive(Debug, PartialEq)]
pub enum Parsed {
    Call { name: String, args: Value },
    Answer(String),
    Invalid(String),
}

fn function(tool: &Value) -> &Value {
    &tool["function"]
}

fn properties(tool: &Value) -> Vec<(String, String)> {
    function(tool)["parameters"]["properties"]
        .as_object()
        .map(|props| props.iter().map(|(k, v)| (k.clone(), v["type"].as_str().unwrap_or("string").to_string())).collect())
        .unwrap_or_default()
}

fn required(tool: &Value) -> Vec<String> {
    function(tool)["parameters"]["required"]
        .as_array()
        .map(|keys| keys.iter().filter_map(|k| k.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn name_of(tool: &Value) -> &str {
    function(tool)["name"].as_str().unwrap_or("")
}

/// The section added to the system prompt: every tool, and one call shown,
/// so the grammar is not the only thing telling the model the shape.
pub fn render_prompt(tools: &[Value]) -> String {
    let mut lines = vec![
        "You have no built-in tool calling. To use a tool, reply with exactly one fenced block tagged tool and nothing else:".to_string(),
        "```tool".into(),
        r#"{"name": "read", "arguments": {"path": "src/app.ts"}}"#.into(),
        "```".into(),
        "The name must be one of the tools below. To answer, reply in plain prose and do not open a tool block.".into(),
        String::new(),
    ];
    for tool in tools {
        let need = required(tool);
        let props: Vec<String> = properties(tool)
            .iter()
            .map(|(key, kind)| format!("{key}: {kind}{}", if need.contains(key) { "" } else { "?" }))
            .collect();
        lines.push(format!("- {}({}) — {}", name_of(tool), props.join(", "), function(tool)["description"].as_str().unwrap_or("")));
    }
    lines.join("\n")
}

/// A GBNF grammar that allows one fenced call for these tools, or a final
/// answer. Each name is tied to its own arguments. A final answer may contain
/// backticks; a reply that opens a ```tool block and does not finish the call
/// is not a final answer.
pub fn grammar(tools: &[Value]) -> String {
    let calls: Vec<String> = tools.iter().map(|t| format!("call-{}", rule_name(name_of(t)))).collect();
    let mut lines = vec![
        "root ::= tool-reply | final-reply".to_string(),
        r#"tool-reply ::= "```tool\n" call "\n```""#.into(),
        format!("call ::= {}", if calls.is_empty() { "call-read".to_string() } else { calls.join(" | ") }),
    ];
    for tool in tools {
        lines.extend(call_rules(tool));
    }
    lines.extend(
        [
            "final-reply ::= final-pieces",
            r#"final-pieces ::= final-chunk final-pieces | final-chunk | "`" | "``" | "```""#,
            r#"final-chunk ::= [^`]+ | "`" [^`] | "``" [^`] | "```" not-tool"#,
            r#"not-tool ::= [^t] | "t" [^o] | "to" [^o] | "too" [^l] | "tool" [^ \t\n]"#,
            r#"ws ::= [ \t\n]*"#,
            r#"string ::= "\"" string-char* "\"""#,
            r#"string-char ::= [^"\\\x00-\x1F] | "\\" (["\\/bfnrt] | "u" hex hex hex hex)"#,
            "hex ::= [0-9a-fA-F]",
            r#"integer ::= "-"? [0-9]+"#,
            r#"number ::= "-"? [0-9]+ ("." [0-9]+)?"#,
            r#"boolean ::= "true" | "false""#,
        ]
        .map(str::to_string),
    );
    lines.join("\n")
}

fn call_rules(tool: &Value) -> Vec<String> {
    let name = rule_name(name_of(tool));
    let mut lines = vec![
        format!(
            r#"call-{name} ::= "{{" ws "\"name\"" ws ":" ws "\"{}\"" ws "," ws "\"arguments\"" ws ":" ws {name}-args ws "}}""#,
            escape_gbnf(name_of(tool))
        ),
        format!("{name}-args ::= {}", args_rule(tool)),
    ];
    let optional = optional_fields(tool);
    if !optional.is_empty() {
        lines.push(format!("{name}-opt ::= {}", optional.join(" | ")));
    }
    lines
}

fn args_rule(tool: &Value) -> String {
    let need = required(tool);
    let props = properties(tool);
    let optional: Vec<&(String, String)> = props.iter().filter(|(k, _)| !need.contains(k)).collect();
    let name = rule_name(name_of(tool));
    let required_body = need.iter().map(|key| field_of(&props, key)).collect::<Vec<_>>().join(r#" ws "," ws "#);
    if need.is_empty() && optional.is_empty() {
        return r#""{" ws "}""#.into();
    }
    if optional.is_empty() {
        return format!(r#""{{" ws {required_body} ws "}}""#);
    }
    // No required key: the first optional stands alone, and further ones follow a comma.
    // A required key is already there, so each optional brings its own comma.
    let tail = if need.is_empty() { format!(r#"({name}-opt (ws "," ws {name}-opt)*)?"#) } else { format!(r#"(ws "," ws {name}-opt)*"#) };
    let body = [required_body, tail].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    format!(r#""{{" ws {body} ws "}}""#)
}

fn optional_fields(tool: &Value) -> Vec<String> {
    let need = required(tool);
    let props = properties(tool);
    props.iter().filter(|(k, _)| !need.contains(k)).map(|(k, _)| field_of(&props, k)).collect()
}

fn field_of(props: &[(String, String)], key: &str) -> String {
    let kind = props.iter().find(|(k, _)| k == key).map(|(_, t)| t.as_str()).unwrap_or("string");
    let value = match kind {
        "integer" => "integer",
        "number" => "number",
        "boolean" => "boolean",
        _ => "string",
    };
    format!(r#""\"{key}\"" ws ":" ws {value}"#)
}

fn rule_name(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    out
}

fn escape_gbnf(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

fn fenced(reply: &str) -> Option<&str> {
    let start = reply.find("```tool")?;
    let rest = &reply[start + "```tool".len()..];
    let lead = &rest[..rest.len() - rest.trim_start().len()];
    let body = &rest[lead.rfind('\n')? + 1..];
    let end = body.find("\n```")?;
    Some(&body[..end])
}

/// The same shape the loop already executes, or a final answer, or why not.
pub fn parse(reply: &str, tools: &[Value]) -> Parsed {
    let Some(body) = fenced(reply) else {
        let text = reply.trim();
        if text.is_empty() {
            return Parsed::Invalid("The reply was empty.".into());
        }
        if reply.contains("```tool") {
            return Parsed::Invalid("The tool block did not close.".into());
        }
        return Parsed::Answer(text.to_string());
    };
    let Ok(value) = serde_json::from_str::<Value>(body) else { return Parsed::Invalid("The tool block was not JSON.".into()) };
    let Some(record) = value.as_object() else { return Parsed::Invalid("The tool block was not an object.".into()) };
    let name = record.get("name").and_then(Value::as_str).unwrap_or("");
    let Some(tool) = tools.iter().find(|t| name_of(t) == name) else {
        return Parsed::Invalid(format!("There is no tool called {}.", if name.is_empty() { "(missing)" } else { name }));
    };
    let Some(given) = record.get("arguments").and_then(Value::as_object) else {
        return Parsed::Invalid("The tool call needs an arguments object.".into());
    };
    for key in required(tool) {
        if matches!(given.get(&key), None | Some(Value::Null)) || given.get(&key) == Some(&json!("")) {
            return Parsed::Invalid(format!("{name} needs {key}."));
        }
    }
    let props = properties(tool);
    for (key, value) in given {
        let Some((_, kind)) = props.iter().find(|(k, _)| k == key) else { continue };
        let fits = match kind.as_str() {
            "string" => value.is_string(),
            "number" | "integer" => value.is_number(),
            "boolean" => value.is_boolean(),
            _ => true,
        };
        if !fits {
            return Parsed::Invalid(format!("{name}.{key} should be a {kind}."));
        }
    }
    Parsed::Call { name: name.to_string(), args: Value::Object(given.clone()) }
}

/// The reply without its tool block, for the repeat guard's prose rule.
pub fn prose_of(reply: &str) -> String {
    let mut out = String::new();
    let mut rest = reply;
    while let Some(start) = rest.find("```tool") {
        out.push_str(&rest[..start]);
        let after = &rest[start + "```tool".len()..];
        match after.find("```") {
            Some(end) => rest = &after[end + 3..],
            None => {
                rest = &rest[start..];
                break;
            }
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> Vec<Value> {
        vec![
            json!({ "type": "function", "function": { "name": "read", "description": "Read a file",
                "parameters": { "type": "object", "properties": { "path": { "type": "string" } }, "required": ["path"] } } }),
            json!({ "type": "function", "function": { "name": "repo_map", "description": "A map",
                "parameters": { "type": "object", "properties": { "focus": { "type": "string" }, "budget": { "type": "number" } } } } }),
        ]
    }

    #[test]
    fn the_prompt_names_every_tool_and_marks_what_is_optional() {
        let prompt = render_prompt(&tools());
        assert!(prompt.contains("- read(path: string) — Read a file"), "{prompt}");
        assert!(prompt.contains("- repo_map(focus: string?, budget: number?) — A map"), "{prompt}");
    }

    #[test]
    fn the_grammar_ties_each_name_to_its_own_arguments() {
        let g = grammar(&tools());
        assert!(g.contains("call ::= call-read | call-repo-map"), "{g}");
        assert!(g.contains(r#"read-args ::= "{" ws "\"path\"" ws ":" ws string ws "}""#), "{g}");
        assert!(g.contains(r#"repo-map-args ::= "{" ws (repo-map-opt (ws "," ws repo-map-opt)*)? ws "}""#), "{g}");
        assert!(g.contains(r#"repo-map-opt ::= "\"focus\"" ws ":" ws string | "\"budget\"" ws ":" ws number"#), "{g}");
        assert!(g.contains(r#"call-repo-map ::= "{" ws "\"name\"" ws ":" ws "\"repo_map\"" ws "," ws "\"arguments\"" ws ":" ws repo-map-args ws "}""#), "{g}");
    }

    #[test]
    fn a_reply_is_a_call_an_answer_or_says_what_is_wrong() {
        let t = tools();
        assert_eq!(parse("```tool\n{\"name\": \"read\", \"arguments\": {\"path\": \"a.rs\"}}\n```", &t), Parsed::Call { name: "read".into(), args: json!({ "path": "a.rs" }) });
        assert_eq!(parse("  The answer is 4. ```rust\nx\n```", &t), Parsed::Answer("The answer is 4. ```rust\nx\n```".into()));
        assert_eq!(parse("", &t), Parsed::Invalid("The reply was empty.".into()));
        assert_eq!(parse("```tool\n{\"name\": \"read\"", &t), Parsed::Invalid("The tool block did not close.".into()));
        assert_eq!(parse("```tool\nnot json\n```", &t), Parsed::Invalid("The tool block was not JSON.".into()));
        assert_eq!(parse("```tool\n{\"name\": \"rm\", \"arguments\": {}}\n```", &t), Parsed::Invalid("There is no tool called rm.".into()));
        assert_eq!(parse("```tool\n{\"name\": \"read\", \"arguments\": {}}\n```", &t), Parsed::Invalid("read needs path.".into()));
        assert_eq!(parse("```tool\n{\"name\": \"repo_map\", \"arguments\": {\"budget\": \"9\"}}\n```", &t), Parsed::Invalid("repo_map.budget should be a number.".into()));
        assert_eq!(prose_of("thinking ```tool\n{}\n``` done"), "thinking  done");
    }
}
