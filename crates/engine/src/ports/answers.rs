//! Поля ответов диагностики и движка: эти чтения собирают ответ по частям, и вывести схему из одного типа не из чего.
//! Названы только имена полей: по ним клиент знает, что искать, а `docs/core/program.json` — что пропало.
//!
//! Верить списку на слово не приходится: проверки портов сверяют с ним каждый настоящий ответ (`tests::shapes`), поэтому
//! лишнее или пропавшее поле роняет их.
use serde_json::{Map, Value, json};

/// Объект с этими полями; все приходят всегда (пустое значение — `null`).
fn object(fields: &[&str]) -> Value {
    object_with(fields, &[])
}

/// Объект, где часть полей приходит не всегда.
fn object_with(always: &[&str], sometimes: &[&str]) -> Value {
    let properties: Map<String, Value> = always
        .iter()
        .chain(sometimes)
        .map(|name| ((*name).to_owned(), json!({})))
        .collect();
    json!({ "type": "object", "properties": properties, "required": always })
}

fn list_of(row: Value) -> Value {
    json!({ "type": "array", "items": row })
}

/// Объект, где имя поля — это имя полки или назначения, а значение — байты.
fn bytes_by_name() -> Value {
    json!({ "type": "object", "additionalProperties": { "type": "integer" } })
}

/// Объект, вложенные объекты которого тоже названы по полям.
fn with_parts(mut whole: Value, parts: Vec<(&str, Value)>) -> Value {
    for (name, part) in parts {
        // `null` на месте части тоже ответ: тогда сверять нечего.
        whole["properties"][name] = part;
    }
    whole
}

pub(super) fn status() -> Value {
    object(&[
        "memory",
        "disk",
        "refused_fragments",
        "last_refusal",
        "replaced_fragments",
        "merged_requests",
        "cost",
        "is_deep",
        "unavailable",
        "is_recording",
    ])
}

pub(super) fn incidents() -> Value {
    list_of(object(&[
        "id",
        "ago_ms",
        "repeats",
        "state",
        "happening",
        "cause",
        "has_gaps",
    ]))
}

pub(super) fn report() -> Value {
    let whole = object(&[
        "incident",
        "program",
        "period",
        "records",
        "losses",
        "explanation",
    ]);
    with_parts(
        whole,
        vec![("program", object(&["version", "os", "processor"]))],
    )
}

pub(super) fn journal() -> Value {
    object(&[
        "rows",
        "matched",
        "covered",
        "losses",
        "clock_error_ns",
        "untimed",
        "unknown",
        "blind",
        "cut",
        "is_complete",
    ])
}

pub(super) fn chain() -> Value {
    object(&[
        "about",
        "links",
        "links_in_all",
        "arrivals",
        "clock_error_ns",
        "unknown",
        "losses",
        "blind",
        "is_complete",
    ])
}

pub(super) fn explain() -> Value {
    object(&[
        "about",
        "lived",
        "delays",
        "points",
        "unfinished",
        "untimed",
        "unknown",
        "cut",
        "unclear",
        "losses",
        "blind",
        "is_certain",
    ])
}

pub(super) fn captures() -> Value {
    let piece = object_with(
        &[
            "point", "taken_ns", "layout", "piece", "title", "bytes", "resource",
        ],
        &["clip", "frame", "at_seconds", "drawn_for", "reduced"],
    );
    let status = object(&[
        "is_ready",
        "taking",
        "ready_frames",
        "card_bytes",
        "refused",
        "last_refusal",
    ]);
    with_parts(
        object(&["pieces", "status"]),
        vec![("pieces", list_of(piece)), ("status", status)],
    )
}

pub(super) fn contents() -> Value {
    let piece = object(&[
        "id",
        "kind",
        "title",
        "format",
        "sensitivity",
        "size",
        "is_included",
    ]);
    with_parts(
        object(&["pieces", "total", "missing", "limits"]),
        vec![
            ("pieces", list_of(piece)),
            ("total", object(&["bytes", "unmeasured"])),
            ("missing", list_of(object(&["kind", "why"]))),
            (
                "limits",
                list_of(object(&["conclusion", "lacking", "words"])),
            ),
        ],
    )
}

pub(super) fn memory() -> Value {
    with_parts(
        object(&["used_bytes", "total_bytes", "allowance"]),
        vec![
            ("used_bytes", bytes_by_name()),
            ("allowance", object(&["budget_bytes", "taken_bytes"])),
        ],
    )
}

pub(super) fn cache() -> Value {
    with_parts(
        object(&["bytes", "total_bytes"]),
        vec![("bytes", bytes_by_name())],
    )
}

pub(super) fn physics() -> Value {
    with_parts(
        object(&[
            "is_counted_here",
            "readiness",
            "basis",
            "broken",
            "revision",
        ]),
        vec![
            (
                "readiness",
                object(&["starts_s", "ready_until_s", "ends_s"]),
            ),
            (
                "basis",
                object(&["because", "kept_until_s", "reshaped", "edited"]),
            ),
            ("broken", object(&["from_s", "to_s"])),
        ],
    )
}
