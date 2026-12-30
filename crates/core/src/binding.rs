use chrono::{DateTime, Datelike, Local, Timelike};

use crate::sensor::SensorSnapshot;

pub fn tokens(template: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let bytes = template.as_bytes();
    let mut index = 0;
    while index + 1 < bytes.len() {
        if bytes[index] == b'{' {
            if bytes[index + 1] == b'{' {
                index += 2;
                continue;
            }
            if let Some(close) = template[index + 1..].find('}') {
                let end = index + 1 + close;
                result.push(&template[index + 1..end]);
                index = end + 1;
                continue;
            }
        }
        index += 1;
    }
    result
}

pub fn expand(template: &str, snapshot: &SensorSnapshot) -> String {
    if !template.contains('{') {
        return template.to_string();
    }
    let mut output = String::with_capacity(template.len() + 8);
    let chars: Vec<char> = template.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '{' && chars.get(index + 1) == Some(&'{') {
            output.push('{');
            index += 2;
        } else if chars[index] == '}' && chars.get(index + 1) == Some(&'}') {
            output.push('}');
            index += 2;
        } else if chars[index] == '{' {
            let Some(relative) = chars[index + 1..].iter().position(|c| *c == '}') else {
                output.extend(chars[index..].iter());
                break;
            };
            let end = index + 1 + relative;
            let token: String = chars[index + 1..end].iter().collect();
            output.push_str(&resolve(&token, snapshot));
            index = end + 1;
        } else {
            output.push(chars[index]);
            index += 1;
        }
    }
    output
}

pub fn resolve(token: &str, snapshot: &SensorSnapshot) -> String {
    let (name, format) = token.split_once(':').unwrap_or((token, ""));
    let name = name.trim();
    if name.eq_ignore_ascii_case("time") || name.eq_ignore_ascii_case("date") {
        let default = if name.eq_ignore_ascii_case("time") {
            "HH:mm"
        } else {
            "yyyy-MM-dd"
        };
        return format_datetime(
            snapshot.timestamp,
            if format.is_empty() { default } else { format },
        );
    }
    match snapshot.find(name) {
        Some(value) if !value.is_missing() => value.display(format),
        _ => "—".into(),
    }
}

pub fn resolve_number(value: &str, snapshot: &SensorSnapshot) -> Option<f64> {
    let text = value.trim();
    if let Some(inner) = text.strip_prefix('{').and_then(|v| v.strip_suffix('}')) {
        if !inner.contains(':') {
            return snapshot.find(inner.trim()).and_then(|v| v.number);
        }
        return resolve(inner, snapshot).trim().parse().ok();
    }
    text.parse().ok()
}

fn format_datetime(time: DateTime<Local>, format: &str) -> String {
    let mut result = String::new();
    let chars: Vec<char> = format.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let rest = || chars.iter().skip(index).take(4).collect::<String>();
        if rest().starts_with("yyyy") {
            result.push_str(&format!("{:04}", time.year()));
            index += 4;
        } else if rest().starts_with("MM") {
            result.push_str(&format!("{:02}", time.month()));
            index += 2;
        } else if rest().starts_with("dd") {
            result.push_str(&format!("{:02}", time.day()));
            index += 2;
        } else if rest().starts_with("HH") {
            result.push_str(&format!("{:02}", time.hour()));
            index += 2;
        } else if rest().starts_with("mm") {
            result.push_str(&format!("{:02}", time.minute()));
            index += 2;
        } else if rest().starts_with("ss") {
            result.push_str(&format!("{:02}", time.second()));
            index += 2;
        } else {
            result.push(chars[index]);
            index += 1;
        }
    }
    result
}

pub fn format_number(number: f64, format: &str, unit: &str) -> String {
    let effective = if format.is_empty() {
        if unit.eq_ignore_ascii_case("FPS") {
            "0"
        } else {
            "0.#"
        }
    } else {
        format
    };
    let (pattern, suffix) = effective.split_once('\'').unwrap_or((effective, ""));
    let suffix = suffix.strip_suffix('\'').unwrap_or(suffix);
    let decimals = pattern.split_once('.').map_or(0, |(_, tail)| {
        tail.chars().take_while(|c| *c == '0' || *c == '#').count()
    });
    let trim = pattern
        .split_once('.')
        .is_some_and(|(_, tail)| tail.contains('#'));
    let scale = 10_f64.powi(decimals as i32);
    let rounded = (number * scale).round() / scale;
    let mut rendered = format!("{rounded:.precisions$}", precisions = decimals);
    if trim && rendered.contains('.') {
        while rendered.ends_with('0') {
            rendered.pop();
        }
        if rendered.ends_with('.') {
            rendered.pop();
        }
    }
    if suffix.is_empty() {
        rendered
    } else {
        format!("{rendered}{suffix}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_sensor_and_escaped_braces() {
        let snapshot = SensorSnapshot::sample(Local::now());
        assert_eq!(
            expand("CPU {cpu.load.total:0'%'} {{ok}}", &snapshot),
            "CPU 37% {ok}"
        );
        assert_eq!(expand("{missing:0}", &snapshot), "—");
    }

    #[test]
    fn trims_optional_decimal_places() {
        assert_eq!(format_number(50.0, "0.#", "°C"), "50");
        assert_eq!(format_number(50.25, "0.00'°C'", ""), "50.25°C");
    }
}
