//! What a tool of an MCP server takes, as a model is told it.
//!
//! llama.cpp makes a grammar of it, which the model's call must follow, and
//! refuses the whole request when there is one thing in it that it cannot
//! read. A chat template reads it too, and some fail where a type is missing.
//! So this passes on a part that both know: types, descriptions, the values
//! allowed, what a list holds and what an object has. References are filled
//! in. Patterns, formats and lengths are left out: the server checks those.

use serde_json::{json, Map, Value};

/// How deep and how large it may be. Of what is past that, only the type is told.
const DEPTH: usize = 8;
const PARTS: usize = 400;

const TYPES: &[&str] = &["string", "number", "integer", "boolean", "array", "object", "null"];

/// The schema of a tool's arguments, always an object with `properties`.
pub fn arguments(schema: Option<&Value>) -> Value {
    let none = json!({});
    let root = schema.unwrap_or(&none);
    let mut cleaning = Cleaning { root, parts: PARTS };
    let mut whole = cleaning.clean(root, 0);
    let properties = whole.remove("properties").unwrap_or_else(|| json!({}));
    let required = whole.remove("required").unwrap_or_else(|| json!([]));
    json!({ "type": "object", "properties": properties, "required": required })
}

struct Cleaning<'a> {
    root: &'a Value,
    parts: usize,
}

impl Cleaning<'_> {
    fn clean(&mut self, schema: &Value, depth: usize) -> Map<String, Value> {
        let mut out = Map::new();
        let Some(given) = schema.as_object() else { return out };
        if depth > DEPTH || self.parts == 0 {
            // Its type is still told, or a list would be asked for as text.
            let target = given.get("$ref").and_then(Value::as_str).and_then(|target| self.root.pointer(target.strip_prefix('#')?));
            if let Some(kind) = target.unwrap_or(schema)["type"].as_str().filter(|kind| TYPES.contains(kind)) {
                out.insert("type".into(), json!(kind));
            }
            return out;
        }
        self.parts -= 1;

        if let Some(target) = given.get("$ref").and_then(Value::as_str) {
            let root = self.root;
            if let Some(found) = target.strip_prefix('#').and_then(|at| root.pointer(at)) {
                out = self.clean(found, depth + 1);
            }
        }
        for part in given.get("allOf").and_then(Value::as_array).into_iter().flatten() {
            let part = self.clean(part, depth + 1);
            merge(&mut out, part);
        }

        let mut own = Map::new();
        if let Some(text) = given.get("description").and_then(Value::as_str) {
            own.insert("description".into(), json!(text));
        }
        if let Some(values) = given.get("enum").and_then(Value::as_array).filter(|values| !values.is_empty()) {
            own.insert("enum".into(), json!(values));
        } else if let Some(value) = given.get("const") {
            own.insert("enum".into(), json!([value]));
        }
        if let Some(value) = given.get("default").filter(|value| !value.is_null()) {
            own.insert("default".into(), value.clone());
        }
        if let Some(properties) = given.get("properties").and_then(Value::as_object) {
            let kept: Map<String, Value> = properties.iter().map(|(name, inner)| (name.clone(), Value::Object(self.typed(inner, depth + 1)))).collect();
            let required: Vec<&str> = given.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter(|name| kept.contains_key(*name)).collect();
            if !required.is_empty() {
                own.insert("required".into(), json!(required));
            }
            own.insert("properties".into(), Value::Object(kept));
        } else if let Some(values) = given.get("additionalProperties").filter(|values| values.as_object().is_some_and(|values| !values.is_empty())) {
            own.insert("additionalProperties".into(), Value::Object(self.typed(values, depth + 1)));
        }
        if let Some(items) = given.get("items").filter(|items| items.as_object().is_some_and(|items| !items.is_empty())) {
            own.insert("items".into(), Value::Object(self.typed(items, depth + 1)));
        }

        // One of several. "Or nothing" is left out: a value that is not
        // required can be left away.
        let mut ways: Vec<Map<String, Value>> = Vec::new();
        for way in ["anyOf", "oneOf"].iter().filter_map(|key| given.get(*key)).filter_map(Value::as_array).flatten() {
            ways.push(self.typed(way, depth + 1));
        }
        match given.get("type") {
            Some(Value::String(kind)) if TYPES.contains(&kind.as_str()) => {
                own.insert("type".into(), json!(kind));
            }
            Some(Value::Array(kinds)) if ways.is_empty() => {
                let kinds = kinds.iter().filter_map(Value::as_str).filter(|kind| TYPES.contains(kind));
                ways = kinds.map(|kind| Map::from_iter([("type".to_string(), json!(kind))])).collect();
            }
            _ => {}
        }
        ways.retain(|way| way.get("type") != Some(&json!("null")));
        // Beside values or properties of its own they only say which go together.
        if ways.len() == 1 {
            let mut only = ways.remove(0);
            merge(&mut only, own);
            own = only;
        } else if ways.len() > 1 && !["enum", "properties"].iter().any(|key| own.contains_key(*key)) {
            if !own.contains_key("type") {
                own.insert("type".into(), ways[0]["type"].clone());
            }
            own.insert("anyOf".into(), json!(ways));
        }
        merge(&mut out, own);
        out
    }

    /// The same, with a type in every case.
    fn typed(&mut self, schema: &Value, depth: usize) -> Map<String, Value> {
        let mut out = self.clean(schema, depth);
        if !out.contains_key("type") {
            let kind = match out.get("enum").and_then(|values| values.get(0)) {
                Some(Value::Number(number)) if number.is_f64() => "number",
                Some(Value::Number(_)) => "integer",
                Some(Value::Bool(_)) => "boolean",
                None if out.contains_key("properties") || out.contains_key("additionalProperties") => "object",
                None if out.contains_key("items") => "array",
                _ => "string",
            };
            out.insert("type".into(), json!(kind));
        }
        out
    }
}

/// Put `more` over what is there, and its properties beside those there.
fn merge(into: &mut Map<String, Value>, more: Map<String, Value>) {
    for (key, value) in more {
        match (into.get_mut(&key), value) {
            (Some(Value::Object(there)), Value::Object(value)) if key == "properties" => there.extend(value),
            (Some(Value::Array(there)), Value::Array(value)) if key == "required" => {
                for name in value {
                    if !there.contains(&name) {
                        there.push(name);
                    }
                }
            }
            (_, value) => {
                into.insert(key, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(properties: Value) -> Value {
        arguments(Some(&json!({ "type": "object", "properties": properties })))["properties"].clone()
    }

    #[test]
    fn values_lists_and_nested_fields_are_passed_on() {
        let given = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "properties": {
                "state": { "type": "string", "enum": ["open", "closed"], "description": "Which", "default": "open" },
                "labels": { "type": "array", "items": { "type": "string", "minLength": 1 }, "maxItems": 100000 },
                "edits": { "type": "array", "items": { "type": "object", "properties": { "old": { "type": "string" }, "new": { "type": "string" } }, "required": ["old", "new"] } },
                "env": { "type": "object", "additionalProperties": { "type": "string" } }
            },
            "required": ["state", "gone"]
        });
        assert_eq!(
            arguments(Some(&given)),
            json!({
                "type": "object",
                "properties": {
                    "state": { "type": "string", "enum": ["open", "closed"], "description": "Which", "default": "open" },
                    "labels": { "type": "array", "items": { "type": "string" } },
                    "edits": { "type": "array", "items": { "type": "object", "properties": { "old": { "type": "string" }, "new": { "type": "string" } }, "required": ["old", "new"] } },
                    "env": { "type": "object", "additionalProperties": { "type": "string" } }
                },
                "required": ["state"]
            })
        );
        let empty = json!({ "type": "object", "properties": {}, "required": [] });
        assert_eq!([arguments(None), arguments(Some(&json!(true))), arguments(Some(&json!({ "type": "object" })))], [empty.clone(), empty.clone(), empty]);
    }

    /// As pydantic and zod write them.
    #[test]
    fn a_value_that_can_be_left_away_keeps_its_type() {
        let got = of(json!({
            "a": { "anyOf": [{ "type": "integer" }, { "type": "null" }], "default": null, "description": "How many" },
            "b": { "type": ["string", "null"] },
            "c": { "anyOf": [{ "type": "string" }, { "type": "array", "items": { "type": "string" } }] },
            "d": { "const": 3 },
            "e": { "description": "Anything" },
            "f": true
        }));
        assert_eq!(got["a"], json!({ "type": "integer", "description": "How many" }));
        assert_eq!(got["b"], json!({ "type": "string" }));
        assert_eq!(got["c"], json!({ "type": "string", "anyOf": [{ "type": "string" }, { "type": "array", "items": { "type": "string" } }] }));
        assert_eq!(got["d"], json!({ "type": "integer", "enum": [3] }));
        assert_eq!((&got["e"]["type"], &got["f"]), (&json!("string"), &json!({ "type": "string" })));
    }

    #[test]
    fn references_are_filled_in_and_one_to_itself_ends() {
        let given = json!({
            "type": "object",
            "properties": {
                "sort": { "allOf": [{ "$ref": "#/$defs/Sort" }], "description": "The order" },
                "tree": { "$ref": "#/$defs/Node" },
                "far": { "$ref": "https://example.com/schema.json" }
            },
            "$defs": {
                "Sort": { "type": "string", "enum": ["up", "down"], "title": "Sort" },
                "Node": { "type": "object", "properties": { "left": { "$ref": "#/$defs/Node" }, "right": { "$ref": "#/$defs/Node" }, "name": { "type": "string" } } }
            }
        });
        let got = arguments(Some(&given));
        assert_eq!(got["properties"]["sort"], json!({ "type": "string", "enum": ["up", "down"], "description": "The order" }));
        assert_eq!(got["properties"]["tree"]["properties"]["left"]["properties"]["name"]["type"], "string");
        let mut end = &got["properties"]["tree"];
        while end.get("properties").is_some() {
            end = &end["properties"]["left"];
        }
        assert_eq!(end, &json!({ "type": "object" }));
        assert_eq!(got["properties"]["far"], json!({ "type": "string" }));
        let text = got.to_string();
        assert!(!text.contains("$ref") && !text.contains("$defs") && text.len() < 40_000, "{}", text.len());
    }
}
