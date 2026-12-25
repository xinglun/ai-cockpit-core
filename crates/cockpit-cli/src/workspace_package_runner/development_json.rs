use anyhow::{Context, Result, bail};
use serde::de::IgnoredAny;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write;

type Fields<'a> = BTreeMap<String, &'a str>;

fn take_value<'a>(remaining: &mut &'a str) -> Result<&'a str> {
    let text = remaining.trim_start();
    let mut values = serde_json::Deserializer::from_str(text).into_iter::<IgnoredAny>();
    values.next().context("missing Cargo metadata value")??;
    let (value, rest) = text.split_at(values.byte_offset());
    *remaining = rest.trim_start();
    Ok(value)
}

fn container_body(text: &str, open: char, close: char) -> Result<&str> {
    Ok(text
        .strip_prefix(open)
        .and_then(|tail| tail.strip_suffix(close))
        .context("invalid Cargo metadata container")?
        .trim())
}

fn take_comma(remaining: &mut &str) -> Result<()> {
    if !remaining.is_empty() {
        *remaining = remaining
            .strip_prefix(',')
            .context("missing Cargo metadata separator")?
            .trim_start();
    }
    Ok(())
}

fn object_fields(text: &str) -> Result<Fields<'_>> {
    let mut fields = BTreeMap::new();
    let mut rest = container_body(text, '{', '}')?;
    while !rest.is_empty() {
        let key = serde_json::from_str(take_value(&mut rest)?)?;
        rest = rest
            .strip_prefix(':')
            .context("missing Cargo metadata field value")?;
        fields.insert(key, take_value(&mut rest)?);
        take_comma(&mut rest)?;
    }
    Ok(fields)
}

pub(super) fn selected_metadata(input: &[u8], selected: &[Value]) -> Result<Vec<u8>> {
    let mut fields = object_fields(std::str::from_utf8(input)?.trim())?;
    let packages = fields
        .get("packages")
        .context("current package inventory is unavailable")?;
    let mut retained = Vec::new();
    let mut items = container_body(packages, '[', ']')?;
    while !items.is_empty() {
        let package = take_value(&mut items)?;
        take_comma(&mut items)?;
        let identity: Value = serde_json::from_str(package)?;
        if selected.contains(&identity["name"]) {
            if !identity["source"].is_null() {
                bail!("selected packages do not match the current workspace inventory");
            }
            retained.push(package);
        }
    }
    if retained.len() != selected.len() {
        bail!("selected packages do not match the current workspace inventory");
    }
    let subset = format!("[{}]", retained.join(","));
    fields.insert("packages".into(), &subset);
    let mut output = String::new();
    write_fields(&fields, &mut output)?;
    text_line(&output)
}

pub(crate) fn report_bytes(report: &Value) -> Result<Vec<u8>> {
    text_line(&serde_json::to_string_pretty(report)?)
}

pub(crate) fn compact_bytes(value: &Value) -> Result<Vec<u8>> {
    let mut output = String::new();
    write_value(&serde_json::to_string(value)?, &mut output)?;
    text_line(&output)
}

fn text_line(text: &str) -> Result<Vec<u8>> {
    let mut out = String::with_capacity(text.len() + 1);
    for ch in text.chars().chain(std::iter::once('\n')) {
        match ch {
            '\n' if cfg!(windows) => out.push_str("\r\n"),
            '\u{7f}'.. => {
                for unit in ch.encode_utf16(&mut [0; 2]) {
                    write!(&mut out, "\\u{unit:04x}")?;
                }
            }
            _ => out.push(ch),
        }
    }
    Ok(out.into_bytes())
}

fn write_fields(fields: &Fields<'_>, out: &mut String) -> Result<()> {
    out.push('{');
    for (index, (key, value)) in fields.iter().enumerate() {
        if index != 0 {
            out.push_str(", ");
        }
        out.push_str(&serde_json::to_string(key)?);
        out.push_str(": ");
        write_value(value, out)?;
    }
    out.push('}');
    Ok(())
}

fn write_value(text: &str, out: &mut String) -> Result<()> {
    match text.as_bytes()[0] {
        b'{' => write_fields(&object_fields(text)?, out)?,
        b'[' => {
            out.push('[');
            let mut items = container_body(text, '[', ']')?;
            while !items.is_empty() {
                write_value(take_value(&mut items)?, out)?;
                take_comma(&mut items)?;
                if !items.is_empty() {
                    out.push_str(", ");
                }
            }
            out.push(']');
        }
        b'"' => out.push_str(&serde_json::to_string(&serde_json::from_str::<String>(
            text,
        )?)?),
        b'-' | b'0'..=b'9' if text.contains(['.', 'e', 'E']) => {
            out.push_str(&float_text(text.parse()?)?);
        }
        _ => out.push_str(if text == "-0" { "0" } else { text }),
    }
    Ok(())
}

fn float_text(number: f64) -> Result<String> {
    let shortest = serde_json::to_string(&number.abs())?;
    let (coefficient, exponent) = shortest.split_once(['e', 'E']).unwrap_or((&shortest, "0"));
    let decimal = coefficient.find('.').unwrap_or(coefficient.len());
    let digits = coefficient.replace('.', "");
    let sign = if number.is_sign_negative() { "-" } else { "" };
    let Some(first) = digits.find(|c| c != '0') else {
        return Ok(format!("{sign}0.0"));
    };
    let exponent = exponent.parse::<i32>()? + decimal as i32 - first as i32 - 1;
    let digits = digits[first..].trim_end_matches('0');
    if !(-4..16).contains(&exponent) {
        let (initial, fraction) = digits.split_at(1);
        let point = if fraction.is_empty() { "" } else { "." };
        return Ok(format!("{sign}{initial}{point}{fraction}e{exponent:+03}"));
    }
    if exponent < 0 {
        return Ok(format!(
            "{sign}0.{}{digits}",
            "0".repeat((-exponent - 1) as usize)
        ));
    }
    let places = exponent as usize + 1;
    if places >= digits.len() {
        return Ok(format!(
            "{sign}{digits}{}.0",
            "0".repeat(places - digits.len())
        ));
    }
    Ok(format!("{sign}{}.{}", &digits[..places], &digits[places..]))
}
