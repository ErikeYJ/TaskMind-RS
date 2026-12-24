use crate::constants::{
    AI_MAX_TASKS, MAX_TASK_CLIENT_CHARS, MAX_TASK_CONTENT_CHARS, MAX_TASK_NOTES_CHARS,
    MAX_TASK_TITLE_CHARS,
};
use crate::date::{is_valid_date_string, is_valid_time_string, now_local, parse_natural_date};
use crate::models::AiTaskExtraction;
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::OnceLock;

fn strip_json_fence(content: &str) -> String {
    let trimmed = content.trim();
    let fenced = fence_regex().captures(trimmed);
    if let Some(caps) = fenced {
        if let Some(inner) = caps.get(1) {
            return inner.as_str().trim().to_string();
        }
    }
    let object_start = trimmed.find('{').map(|v| v as isize);
    let array_start = trimmed.find('[').map(|v| v as isize);
    let start = match (object_start, array_start) {
        (Some(o), Some(a)) => Some(o.min(a)),
        (Some(o), None) => Some(o),
        (None, Some(a)) => Some(a),
        (None, None) => None,
    };
    if let Some(start) = start {
        let object_end = trimmed.rfind('}').map(|v| v as isize).unwrap_or(-1);
        let array_end = trimmed.rfind(']').map(|v| v as isize).unwrap_or(-1);
        let end = object_end.max(array_end);
        if end > start {
            return trimmed[start as usize..=(end as usize)].to_string();
        }
    }
    trimmed.to_string()
}

fn fence_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)^```(?:json)?\s*(.*?)\s*```$").unwrap())
}

fn string_field(record: &serde_json::Map<String, Value>, key: &str) -> String {
    record
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn nullable_string_field(record: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    match record.get(key) {
        Some(Value::String(s)) => Some(s.clone()),
        _ => None,
    }
}

fn number_field(record: &serde_json::Map<String, Value>, key: &str) -> Option<f64> {
    record.get(key).and_then(|v| v.as_f64()).filter(|v| v.is_finite())
}

fn truncate_chars(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

pub fn normalize_ai_task_extraction(raw: &Value) -> Option<AiTaskExtraction> {
    let Value::Object(record) = raw else {
        return None;
    };

    let title = string_field(record, "title").trim().to_string();
    if title.is_empty() {
        return None;
    }

    let mut due_date = nullable_string_field(record, "dueDate")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let mut due_time = nullable_string_field(record, "dueTime")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());

    if let Some(date) = due_date.as_deref() {
        if !is_valid_date_string(Some(date)) {
            let combined = format!("{} {}", date, due_time.clone().unwrap_or_default());
            let natural = parse_natural_date(&combined, now_local());
            due_date = natural.due_date;
            if due_time.is_none() {
                due_time = natural.due_time;
            }
        }
    }

    if let Some(time) = due_time.as_deref() {
        if !is_valid_time_string(Some(time)) {
            let natural = parse_natural_date(time, now_local());
            due_time = natural.due_time;
            if due_date.is_none() {
                due_date = natural.due_date;
            }
        }
    }

    if due_date.is_none() {
        due_time = None;
    } else if due_time
        .as_deref()
        .is_some_and(|time| !is_valid_time_string(Some(time)))
    {
        due_time = None;
    }

    let content = string_field(record, "content").trim().to_string();
    let notes = string_field(record, "notes").trim().to_string();
    let client = nullable_string_field(record, "client")
        .map(|v| truncate_chars(v.trim(), MAX_TASK_CLIENT_CHARS))
        .filter(|v| !v.is_empty());
    let confidence = number_field(record, "confidence").map(|v| v.clamp(0.0, 1.0));

    Some(AiTaskExtraction {
        title: truncate_chars(&title, MAX_TASK_TITLE_CHARS),
        content: truncate_chars(&content, MAX_TASK_CONTENT_CHARS),
        client,
        due_date,
        due_time,
        notes: truncate_chars(&notes, MAX_TASK_NOTES_CHARS),
        confidence,
    })
}

fn task_fingerprint(task: &AiTaskExtraction) -> String {
    let normalize = |value: Option<&str>| -> String {
        value
            .unwrap_or("")
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    [
        normalize(Some(&task.title)),
        normalize(task.client.as_deref()),
        task.due_date.clone().unwrap_or_default(),
        task.due_time.clone().unwrap_or_default(),
        normalize(Some(&task.content)),
        normalize(Some(&task.notes)),
    ]
    .join("|")
}

pub fn dedupe_ai_tasks(tasks: Vec<AiTaskExtraction>) -> Vec<AiTaskExtraction> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for task in tasks {
        let key = task_fingerprint(&task);
        if seen.insert(key) {
            result.push(task);
        }
    }
    result
}

pub fn normalize_ai_task_list(raw: &Value) -> Vec<AiTaskExtraction> {
    let mut candidates: Vec<&Value> = Vec::new();
    match raw {
        Value::Array(items) => candidates.extend(items.iter()),
        Value::Object(record) => {
            if let Some(Value::Array(items)) = record.get("tasks") {
                candidates.extend(items.iter());
            } else {
                candidates.push(raw);
            }
        }
        _ => {}
    }
    let normalized: Vec<AiTaskExtraction> = candidates
        .into_iter()
        .filter_map(normalize_ai_task_extraction)
        .collect();
    let mut deduped = dedupe_ai_tasks(normalized);
    deduped.truncate(AI_MAX_TASKS);
    deduped
}

#[derive(Debug, Clone, PartialEq)]
pub enum AiTaskParseResult {
    InvalidJson,
    Ok(Vec<AiTaskExtraction>),
}

pub fn parse_ai_task_response(content: &str) -> AiTaskParseResult {
    let stripped = strip_json_fence(content);
    let parsed: Value = match serde_json::from_str(&stripped) {
        Ok(value) => value,
        Err(_) => return AiTaskParseResult::InvalidJson,
    };
    AiTaskParseResult::Ok(normalize_ai_task_list(&parsed))
}
