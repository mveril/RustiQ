//! Render data literals using the Nickel 0.19 string escape syntax.
use std::fmt::{self, Write};

use nickel_lang_core::pretty::ident_quoted;
use serde_json::Value;

use super::RenderError;

pub(crate) fn render(value: &Value) -> Result<String, RenderError> {
    let mut output = String::new();
    write_value(&mut output, value, 0)?;
    output.push('\n');
    Ok(output)
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_value(out: &mut String, value: &Value, depth: usize) -> fmt::Result {
    match value {
        Value::Object(fields) => {
            if fields.is_empty() {
                return out.write_str("{}");
            }
            out.push_str("{\n");
            for (key, value) in fields {
                indent(out, depth + 1);
                // Nickel's identifier helper handles keywords. Only pass unescaped
                // ASCII identifier characters to it. Quote everything else ourselves.
                if key
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                {
                    out.push_str(&ident_quoted(key.as_str()));
                } else {
                    write_string(out, key)?;
                }
                out.push_str(" = ");
                write_value(out, value, depth + 1)?;
                out.push_str(",\n");
            }
            indent(out, depth);
            out.write_char('}')
        }
        Value::Array(values) => {
            if values.is_empty() {
                return out.write_str("[]");
            }
            out.push_str("[\n");
            for value in values {
                indent(out, depth + 1);
                write_value(out, value, depth + 1)?;
                out.push_str(",\n");
            }
            indent(out, depth);
            out.write_char(']')
        }
        Value::String(value) => write_string(out, value),
        Value::Number(value) => write!(out, "{value}"),
        Value::Bool(value) => write!(out, "{value}"),
        Value::Null => out.write_str("null"),
    }
}

fn write_string(out: &mut String, value: &str) -> fmt::Result {
    out.write_char('"')?;
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.write_str("\\\\")?,
            '"' => out.write_str("\\\"")?,
            '%' if chars.peek() == Some(&'{') => out.write_str("\\%")?,
            '\n' => out.write_str("\\n")?,
            '\r' => out.write_str("\\r")?,
            '\t' => out.write_str("\\t")?,
            c if c.is_control() => write!(out, "\\u{{{:x}}}", u32::from(c))?,
            c => out.write_char(c)?,
        }
    }
    out.write_char('"')
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::render;
    use crate::{config::Units, parse_nickel};

    #[cfg_attr(
        all(target_arch = "wasm32", target_os = "unknown"),
        wasm_bindgen_test::wasm_bindgen_test
    )]
    #[cfg_attr(not(all(target_arch = "wasm32", target_os = "unknown")), test)]
    fn data_literals_escape_fields_and_strings() {
        let key = "a\t\n\r\"\\%{oops}雪\0";
        let value = "Bohr";
        let string = "x\u{001f}\r\t\n\\\"%{oops}☃";
        let data = json!({ (key): [value, null, string], "if": "sto-3g" });
        let data = render(&data).expect("a data literal");
        let key = render(&json!(key)).expect("a string literal");
        let source = format!(
            r#"let data = {data} in
            let values = std.record.get {key} data in
            {{
              basis.name = data."if",
              molecule.units = std.array.first values,
              molecule.geometry =
                if std.array.at 1 values == null then std.array.at 2 values else "wrong.xyz",
            }}"#
        );
        let input = parse_nickel("literal.ncl", &source).expect("valid Nickel");
        assert_eq!(input[0].molecule.units, Units::Bohr);
        assert_eq!(input[0].molecule.geometry.to_str(), Some(string));
    }
}
