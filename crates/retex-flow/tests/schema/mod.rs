//! A validator for the part of JSON Schema that the schema of the Flow
//! model uses. A keyword or a pattern that it does not know is an error,
//! so that the schema cannot ask for more than is checked.

use serde_json::Value;

/// The schema of the Flow model.
pub fn schema() -> Value {
    let text = include_str!("../../schema/flow-0.3.schema.json");
    serde_json::from_str(text).expect("the schema is JSON")
}

/// Where and how `json` does not conform to the schema of the Flow model.
pub fn errors(json: &str) -> Vec<String> {
    let value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(e) => return vec![format!("no JSON: {e}")],
    };
    let root = schema();
    let mut out = Vec::new();
    validate(&root, &root, &value, "", &mut out);
    out
}

fn validate(root: &Value, schema: &Value, value: &Value, at: &str, out: &mut Vec<String>) {
    let schema = schema.as_object().expect("a schema is an object");
    let mut error = |e: String| out.push(format!("{at}: {e}"));
    let none = serde_json::Map::new();
    let properties = schema.get("properties").and_then(Value::as_object);
    let properties = properties.unwrap_or(&none);
    let mut inner: Vec<(&Value, &Value, String)> = Vec::new();
    for (keyword, k) in schema {
        match keyword.as_str() {
            "$schema" | "$id" | "$defs" | "title" | "description" | "properties" => {}
            "$ref" => {
                let path = k.as_str().and_then(|r| r.strip_prefix('#'));
                let to = path.and_then(|p| root.pointer(p)).expect("a definition");
                inner.push((to, value, String::new()));
            }
            "oneOf" => {
                let forms = k.as_array().expect("an array");
                let tried = forms.iter().map(|f| {
                    let mut errors = Vec::new();
                    validate(root, f, value, at, &mut errors);
                    errors
                });
                let tried: Vec<Vec<String>> = tried.collect();
                let fit = tried.iter().filter(|e| e.is_empty()).count();
                if fit != 1 {
                    // The errors of the form that comes nearest: the one
                    // whose errors are deepest.
                    let depth = |e: &Vec<String>| {
                        let depth =
                            |e: &String| e.split(": ").next().map_or(0, |p| p.matches('/').count());
                        e.iter().map(depth).max()
                    };
                    let near = tried.iter().max_by_key(|e| depth(e));
                    let near = near.map_or(String::new(), |e| e.join("; "));
                    error(format!("{fit} of the forms fit ({near})"));
                }
            }
            "not" => {
                let mut errors = Vec::new();
                validate(root, k, value, at, &mut errors);
                if errors.is_empty() {
                    error(format!("{value} is excluded"));
                }
            }
            "enum" => {
                if !k.as_array().expect("an array").contains(value) {
                    error(format!("{value} is not one of {k}"));
                }
            }
            "const" => {
                if k != value {
                    error(format!("{value} is not {k}"));
                }
            }
            "type" => {
                let ok = match k.as_str().expect("one type") {
                    "object" => value.is_object(),
                    "array" => value.is_array(),
                    "string" => value.is_string(),
                    "boolean" => value.is_boolean(),
                    "number" => value.is_number(),
                    "integer" => value.as_f64().is_some_and(|v| v.fract() == 0.0),
                    t => panic!("type {t}"),
                };
                if !ok {
                    error(format!("{value} is no {k}"));
                }
            }
            "minimum" | "maximum" => {
                let (v, limit) = (value.as_f64(), k.as_f64().expect("a number"));
                let below = keyword == "maximum";
                if v.is_some_and(|v| if below { v > limit } else { v < limit }) {
                    error(format!("{value} is beyond the {keyword} {k}"));
                }
            }
            "minItems" | "maxItems" => {
                let (n, limit) = (value.as_array().map(Vec::len), k.as_u64());
                let limit = limit.expect("a number") as usize;
                let below = keyword == "maxItems";
                if n.is_some_and(|n| if below { n > limit } else { n < limit }) {
                    error(format!("not {k} items"));
                }
            }
            "pattern" => {
                let p = k.as_str().expect("a text");
                if value.as_str().is_some_and(|t| !matches(p, t)) {
                    error(format!("{value} does not match {p}"));
                }
            }
            "required" => {
                for name in k.as_array().expect("an array") {
                    let name = name.as_str().expect("a name");
                    if value.as_object().is_some_and(|o| !o.contains_key(name)) {
                        error(format!("{name} is missing"));
                    }
                }
            }
            "items" => {
                for (n, v) in value.as_array().into_iter().flatten().enumerate() {
                    inner.push((k, v, format!("/{n}")));
                }
            }
            "propertyNames" => {
                for name in value.as_object().into_iter().flat_map(|o| o.keys()) {
                    let mut errors = Vec::new();
                    validate(root, k, &Value::String(name.clone()), at, &mut errors);
                    errors.into_iter().for_each(&mut error);
                }
            }
            "additionalProperties" => {
                for (name, v) in value.as_object().into_iter().flatten() {
                    if properties.contains_key(name) {
                        continue;
                    }
                    if *k == Value::Bool(false) {
                        error(format!("{name} is not defined"));
                    } else {
                        inner.push((k, v, format!("/{name}")));
                    }
                }
            }
            other => panic!("the keyword {other} is not implemented"),
        }
    }
    for (name, s) in properties {
        if let Some(v) = value.get(name) {
            inner.push((s, v, format!("/{name}")));
        }
    }
    for (s, v, step) in inner {
        validate(root, s, v, &format!("{at}{step}"), out);
    }
}

/// Whether `t` matches `pattern`, one of the schema's regular expressions.
fn matches(pattern: &str, t: &str) -> bool {
    let hex = |t: &str| t.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'));
    match pattern {
        "^#[0-9a-f]{6}$" => t.strip_prefix('#').is_some_and(|t| t.len() == 6 && hex(t)),
        "^[0-9a-f]{64}$" => t.len() == 64 && hex(t),
        "^[0-9]{4}(-[0-9]{2}(-[0-9]{2})?)?$" => {
            let parts: Vec<&str> = t.split('-').collect();
            parts.len() <= 3
                && parts
                    .iter()
                    .zip([4, 2, 2])
                    .all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_digit()))
        }
        "^[A-Za-z0-9_-][A-Za-z0-9._-]*(/[A-Za-z0-9_-][A-Za-z0-9._-]*)*$" => {
            let c = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
            t.split('/')
                .all(|p| !p.is_empty() && !p.starts_with('.') && p.chars().all(c))
        }
        "\\.(/|$)" => t.contains("./") || t.ends_with('.'),
        p => panic!("the pattern {p} is not implemented"),
    }
}
