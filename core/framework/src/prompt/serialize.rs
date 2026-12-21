use serde_json::{Number, Value};

use crate::types::ToolDefinition;

pub(crate) fn tool_definition_tojson(definition: &ToolDefinition) -> String {
    let mut output = String::new();
    output.push_str("{\"type\": \"function\", \"function\": {\"name\": ");
    write_json_string(&definition.name, &mut output);
    output.push_str(", \"description\": ");
    write_json_string(&definition.description, &mut output);
    output.push_str(", \"parameters\": ");
    write_json_value(&definition.parameters, &mut output);
    output.push_str("}}");
    output
}

pub(crate) fn python_number_string(number: &Number) -> String {
    if !number.is_f64() {
        return number.to_string();
    }
    python_float_repr(&number.to_string())
}

fn python_float_repr(raw: &str) -> String {
    let (sign, body) = match raw.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", raw),
    };
    let (mantissa, exp10) = match body.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().unwrap_or(0)),
        None => (body, 0),
    };
    let (int_part, frac_part) = match mantissa.split_once('.') {
        Some((int_part, frac_part)) => (int_part, frac_part),
        None => (mantissa, ""),
    };
    let mut digits = String::with_capacity(int_part.len() + frac_part.len());
    digits.push_str(int_part);
    digits.push_str(frac_part);
    let mut point_pos = int_part.len() as i32;
    let leading_zeros = digits.bytes().take_while(|byte| *byte == b'0').count();
    if leading_zeros == digits.len() {
        return format!("{sign}0.0");
    }
    digits.drain(..leading_zeros);
    point_pos -= leading_zeros as i32;
    let trailing_zeros = digits
        .bytes()
        .rev()
        .take_while(|byte| *byte == b'0')
        .count();
    if trailing_zeros > 0 {
        digits.truncate(digits.len() - trailing_zeros);
    }
    point_pos += exp10;
    let exponent = point_pos - 1;
    let mut output = String::new();
    output.push_str(sign);
    if exponent < -4 || exponent >= 16 {
        let mut characters = digits.chars();
        if let Some(first) = characters.next() {
            output.push(first);
        }
        let rest = characters.as_str();
        if !rest.is_empty() {
            output.push('.');
            output.push_str(rest);
        }
        output.push('e');
        output.push(if exponent < 0 { '-' } else { '+' });
        let magnitude = exponent.unsigned_abs();
        if magnitude < 10 {
            output.push('0');
        }
        output.push_str(&magnitude.to_string());
        return output;
    }
    if point_pos <= 0 {
        output.push_str("0.");
        for _ in 0..-point_pos {
            output.push('0');
        }
        output.push_str(&digits);
    } else if point_pos as usize >= digits.len() {
        output.push_str(&digits);
        for _ in 0..(point_pos as usize - digits.len()) {
            output.push('0');
        }
        output.push_str(".0");
    } else {
        let split = point_pos as usize;
        output.push_str(&digits[..split]);
        output.push('.');
        output.push_str(&digits[split..]);
    }
    output
}

pub(crate) fn write_json_value(value: &Value, output: &mut String) {
    match value {
        Value::Null => output.push_str("null"),
        Value::Bool(true) => output.push_str("true"),
        Value::Bool(false) => output.push_str("false"),
        Value::Number(number) => output.push_str(&python_number_string(number)),
        Value::String(text) => write_json_string(text, output),
        Value::Array(items) => {
            output.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.push_str(", ");
                }
                write_json_value(item, output);
            }
            output.push(']');
        }
        Value::Object(object) => {
            output.push('{');
            for (index, (key, item)) in object.iter().enumerate() {
                if index > 0 {
                    output.push_str(", ");
                }
                write_json_string(key, output);
                output.push_str(": ");
                write_json_value(item, output);
            }
            output.push('}');
        }
    }
}

pub(crate) fn write_json_string(text: &str, output: &mut String) {
    output.push('"');
    for character in text.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\u{08}' => output.push_str("\\b"),
            '\u{0c}' => output.push_str("\\f"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            character if (character as u32) < 0x20 => {
                output.push_str(&format!("\\u{:04x}", character as u32));
            }
            character => output.push(character),
        }
    }
    output.push('"');
}
