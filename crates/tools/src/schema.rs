//! Checks the arguments a model wrote against the tool's own description of them.

use serde_json::Value;

/// Models often write "10" for 10 or null for "not given". Both are clear enough to be put right; everything else is an error.
pub fn tidy(schema: &Value, value: &mut Value) {
    let (Some(properties), Value::Object(object)) = (schema["properties"].as_object(), value) else { return };
    let required: Vec<&str> = schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    object.retain(|k, v| !v.is_null() || required.contains(&k.as_str()) || !properties.contains_key(k));
    for (name, wanted) in properties {
        let Some(given) = object.get_mut(name) else { continue };
        let kind = wanted["type"].as_str().unwrap_or("");
        let better = match (kind, &*given) {
            ("integer", Value::String(s)) => s.trim().parse::<i64>().ok().map(Value::from),
            ("integer", Value::Number(n)) if !n.is_i64() && !n.is_u64() => {
                n.as_f64().filter(|f| f.fract() == 0.0 && f.abs() < 9e15).map(|f| Value::from(f as i64))
            }
            ("number", Value::String(s)) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()).map(Value::from),
            ("boolean", Value::String(s)) => match s.trim() {
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                _ => None,
            },
            // A list or object that was written as text.
            ("array", Value::String(s)) if s.trim_start().starts_with('[') => serde_json::from_str(s).ok(),
            ("object", Value::String(s)) if s.trim_start().starts_with('{') => serde_json::from_str(s).ok(),
            _ => None,
        };
        if let Some(better) = better {
            *given = better;
        }
        if kind == "object" {
            tidy(wanted, given);
        }
    }
}

/// Can this description be used at all? For tools that come from somewhere else.
pub fn usable(schema: &Value) -> Result<(), String> {
    jsonschema::validator_for(schema).map(|_| ()).map_err(|e| e.to_string())
}

/// Every mistake in one sentence each, so that the model can put all of them right in one go.
pub fn check(schema: &Value, value: &Value) -> Result<(), String> {
    let validator = jsonschema::validator_for(schema)
        .map_err(|e| format!("The description of this tool's arguments cannot be used: {e}"))?;
    let mistakes: Vec<String> = validator
        .iter_errors(value)
        .take(8)
        .map(|e| {
            let at = e.instance_path().to_string();
            // The error quotes the value, which may be a whole file.
            let mut what = e.to_string();
            if what.len() > 300 {
                let mut cut = 300;
                while !what.is_char_boundary(cut) {
                    cut -= 1;
                }
                what.truncate(cut);
                what.push('…');
            }
            if at.is_empty() { what } else { format!("{at}: {what}") }
        })
        .collect();
    if mistakes.is_empty() { Ok(()) } else { Err(mistakes.join("; ")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        json!({ "type": "object", "additionalProperties": false, "required": ["path"], "properties": {
            "path": { "type": "string" }, "max": { "type": "integer", "minimum": 1, "maximum": 10 }, "deep": { "type": "boolean" },
            "list": { "type": "array", "items": { "type": "string" } } } })
    }

    #[test]
    fn clear_slips_are_put_right() {
        let mut v = json!({ "path": "a", "max": "5", "deep": "true", "list": "[\"x\"]" });
        tidy(&schema(), &mut v);
        assert_eq!(v, json!({ "path": "a", "max": 5, "deep": true, "list": ["x"] }));
        let mut v = json!({ "path": "a", "max": 5.0, "deep": null });
        tidy(&schema(), &mut v);
        assert_eq!(v, json!({ "path": "a", "max": 5 }));
        check(&schema(), &v).unwrap();
    }

    #[test]
    fn real_mistakes_are_named() {
        let mut v = json!({ "max": "many", "other": 1 });
        tidy(&schema(), &mut v);
        let why = check(&schema(), &v).unwrap_err();
        assert!(why.contains("path") && why.contains("/max") && why.contains("other"), "{why}");
        assert!(check(&schema(), &json!({ "path": "a", "max": 11 })).is_err());
        assert!(check(&schema(), &json!([])).is_err());
        assert!(check(&schema(), &json!({ "path": 3, "list": ["x".repeat(5000)] })).unwrap_err().len() < 1000);
    }
}
