// SPDX-License-Identifier: GPL-3.0-or-later

//! The tool's output: rows as short text lines or JSON, row filters and limits, the `--out`
//! file, and SHA-256 digests. JSON objects keep their keys sorted (serde_json's map) and floats
//! print as their shortest round-trip text, so the same answer is the same bytes.

use super::{Args, Failure, Outcome};
use serde_json::Value;
use sha2::Digest;

// The rows a text answer shows by default.
const TEXT_ROWS: usize = 40;

/// The SHA-256 of `bytes`, lower-case hex.
pub(super) fn sha256(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Rewrites every number that is exactly an `f32` (all the simulation's floats are) as that
/// `f32`'s shortest round-trip text, so `0.08f32` prints `0.08`, not `0.07999999821186066`; the
/// value read back as `f32` is the same bits. Other numbers stay as they are.
pub(super) fn tidy(value: &mut Value) {
    match value {
        Value::Number(n) if n.is_f64() => {
            let v = n.as_f64().unwrap_or_default();
            let narrow = v as f32;
            if f64::from(narrow) == v
                && let Some(short) = format!("{narrow}").parse::<f64>().ok().and_then(serde_json::Number::from_f64)
            {
                *n = short;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(tidy),
        Value::Object(map) => map.values_mut().for_each(tidy),
        _ => {}
    }
}

/// [`tidy`] on a copy.
pub(super) fn tidied(value: &Value) -> Value {
    let mut copy = value.clone();
    tidy(&mut copy);
    copy
}

// One value as short text: floats to three decimals (four below 0.1), arrays inline.
fn short(value: &Value) -> String {
    match value {
        Value::Number(n) if n.is_f64() => {
            let v = n.as_f64().unwrap_or_default();
            if v != 0.0 && v.abs() < 0.1 {
                format!("{v:.4}")
            } else {
                format!("{v:.3}")
            }
        }
        Value::String(s) => s.clone(),
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(short).collect();
            format!("[{}]", inner.join(","))
        }
        Value::Object(map) => {
            let inner: Vec<String> = map.iter().map(|(k, v)| format!("{k}={}", short(v))).collect();
            format!("{{{}}}", inner.join(" "))
        }
        other => other.to_string(),
    }
}

/// A row as one text line: `key=value` pairs in key order, `key` alone first when `lead`
/// names one present in the row.
pub(super) fn text_line(row: &Value, lead: &[&str]) -> String {
    let Value::Object(map) = row else {
        return short(row);
    };
    let mut parts: Vec<String> = lead
        .iter()
        .filter_map(|key| map.get(*key).map(|v| format!("{key}={}", short(v))))
        .collect();
    parts.extend(
        map.iter()
            .filter(|(k, _)| !lead.contains(&k.as_str()))
            .map(|(k, v)| format!("{k}={}", short(v))),
    );
    parts.join("  ")
}

/// Whether `row` passes every `--where` filter: `FIELD=VALUE` or `FIELD!=VALUE` on a top-level
/// field, compared as short text (a missing field is the empty text).
pub(super) fn passes(row: &Value, filters: &[(String, bool, String)]) -> bool {
    filters.iter().all(|(field, equal, value)| {
        let text = row.get(field).map(short).unwrap_or_default();
        (text == *value) == *equal
    })
}

/// The `--where` filters.
pub(super) fn filters(args: &Args) -> Outcome<Vec<(String, bool, String)>> {
    args.values
        .iter()
        .filter(|(k, _)| k == "--where")
        .map(|(_, expr)| {
            if let Some((field, value)) = expr.split_once("!=") {
                Ok((field.to_owned(), false, value.to_owned()))
            } else if let Some((field, value)) = expr.split_once('=') {
                Ok((field.to_owned(), true, value.to_owned()))
            } else {
                Err(Failure::from(format!("--where expects FIELD=VALUE or FIELD!=VALUE, not '{expr}'")))
            }
        })
        .collect()
}

/// An answer of `rows` with a `summary`: `--out FILE` writes the rows as JSON lines (and the
/// summary as the last line) and prints the summary; `--json` prints one JSON document; else a
/// text line per row, at most `--rows` (40) of them, then the summary.
pub(super) fn answer(args: &Args, rows: &[Value], summary: &Value, lead: &[&str]) -> Outcome<String> {
    let rows: Vec<Value> = rows.iter().map(tidied).collect();
    let summary = &tidied(summary);
    if let Some(out) = args.value("--out") {
        super::packs::guard_path(std::path::Path::new(out))?;
        let mut text = String::new();
        for row in &rows {
            text.push_str(&row.to_string());
            text.push('\n');
        }
        text.push_str(&summary.to_string());
        text.push('\n');
        std::fs::write(out, &text).map_err(|e| format!("{out}: {e}"))?;
        return Ok(format!("{}  sha256={}\n", text_line(summary, &[]), sha256(text.as_bytes())));
    }
    if args.switch("--json") {
        let document = serde_json::json!({"rows": rows, "summary": summary});
        return Ok(format!("{document}\n"));
    }
    let limit = match args.value("--rows") {
        Some(n) => n
            .parse::<usize>()
            .map_err(|_| format!("--rows expects a count, not '{n}'"))?,
        None => TEXT_ROWS,
    };
    let mut text = String::new();
    for row in rows.iter().take(limit) {
        text.push_str(&text_line(row, lead));
        text.push('\n');
    }
    if rows.len() > limit {
        text.push_str(&format!("... {} more rows (--rows, --where, --out)\n", rows.len() - limit));
    }
    text.push_str(&text_line(summary, &[]));
    text.push('\n');
    Ok(text)
}
