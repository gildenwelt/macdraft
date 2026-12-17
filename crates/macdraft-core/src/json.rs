//! JSON in the notation of the original program, so that an unchanged map is written back
//! byte by byte.

use serde_json::Value;

/// Writes `value` with tabs, one item per line and a final newline. Empty containers hold one
/// empty line.
pub fn write(value: &Value) -> String {
    let mut out = String::new();
    write_value(&mut out, value, 0);
    out.push('\n');
    out
}

fn write_value(out: &mut String, value: &Value, depth: usize) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => write_string(out, s),
        Value::Array(items) => {
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                separate(out, i, depth);
                write_value(out, item, depth + 1);
            }
            close(out, ']', depth);
        }
        Value::Object(map) => {
            out.push_str("{\n");
            for (i, (key, item)) in map.iter().enumerate() {
                separate(out, i, depth);
                write_string(out, key);
                out.push_str(": ");
                write_value(out, item, depth + 1);
            }
            close(out, '}', depth);
        }
    }
}

fn separate(out: &mut String, index: usize, depth: usize) {
    if index > 0 {
        out.push_str(",\n");
    }
    indent(out, depth + 1);
}

fn close(out: &mut String, bracket: char, depth: usize) {
    out.push('\n');
    indent(out, depth);
    out.push(bracket);
}

fn indent(out: &mut String, depth: usize) {
    out.extend(std::iter::repeat_n('\t', depth));
}

fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_numbers_and_layout() {
        let text = "{\n\t\"b\": 1.50,\n\t\"a\": [\n\t\t1e-05,\n\t\t-0\n\t],\n\t\"empty\": {\n\n\t},\n\t\"list\": [\n\n\t],\n\t\"s\": \"a\\\"\\\\\\n\\tä\",\n\t\"n\": null\n}\n";
        let value: Value = serde_json::from_str(text).unwrap();
        assert_eq!(write(&value), text);
    }
}
