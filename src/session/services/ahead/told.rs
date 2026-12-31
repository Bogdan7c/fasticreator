//! Что служба `cache.prepare` рассказывает клиентам о готовом: чтения `cache.progress` и `cache.clips`.
use super::{pieces::shelf_of, turns::Preparing};
use crate::{
    engine::{
        ahead::{
            footage::{FootageKind, FootagePlan},
            proxies::ProxyPlan,
        },
        cache_kind::CacheKind,
    },
    session::works::craft::Telling,
};
use protocol::{ActsOn, Right, Value};
use serde_json::json;

pub const PROGRESS: &str = "cache.progress";
pub const CLIPS: &str = "cache.clips";

const KINDS: [FootageKind; 3] = [FootageKind::Clean, FootageKind::Detail, FootageKind::Smooth];

/// По строке на каждый вид.
pub(super) fn totals_of(footage: &FootagePlan, proxies: &ProxyPlan) -> Vec<Value> {
    let footage = KINDS.iter().map(|kind| {
        let totals = footage.totals(*kind);
        json!({
            "what": shelf_of(*kind),
            "ready": totals.ready,
            "missing": totals.missing,
            "failed_clips": totals.hopeless_clips,
        })
    });
    let proxies = json!({
        "what": CacheKind::Proxies,
        "ready": proxies.ready(),
        "missing": proxies.missing(),
        "unmeasured": proxies.unmeasured(),
    });
    footage.chain([proxies]).collect()
}

/// По строке на каждое улучшение, о котором просил клип.
pub(super) fn clips_of(footage: &FootagePlan, preparing: &Preparing) -> Vec<Value> {
    let running = preparing.running();
    let is_running = |kind: FootageKind, source: &std::path::Path| {
        let piece = running.as_ref().map(|own| &*own.piece);
        piece.is_some_and(|piece| piece.improves(kind, source).is_some())
    };
    let clips = footage.clips().map(|(kind, clip, state)| {
        let is_ready = state.share >= 1.0;
        json!({
            "clip": format!("clip:{clip}"),
            "what": shelf_of(kind),
            "ready": state.share,
            "state": if is_ready {
                "ready"
            } else if state.is_hopeless {
                "failed"
            } else if is_running(kind, state.source) {
                "working"
            } else {
                "waiting"
            },
        })
    });
    clips.collect()
}

fn kinds() -> Value {
    json!({
        "enum": KINDS.map(shelf_of),
        "description": "clean-footage — файлы без шума, detailed-footage — с прибавленными деталями, smooth-frames — плавные кадры.",
    })
}

/// Описание чтения `cache.progress`.
pub(super) fn progress() -> Telling {
    let mut what = kinds();
    what["enum"] = json!([
        CacheKind::CleanFootage,
        CacheKind::DetailedFootage,
        CacheKind::SmoothFrames,
        CacheKind::Proxies,
    ]);
    let kind = json!({
        "type": "object",
        "properties": {
            "what": what,
            "ready": { "type": "integer", "description": "Сколько нужно монтажу и уже лежит в кеше: кадров у smooth-frames, у остальных — кусков файлов." },
            "missing": { "type": "integer", "description": "Сколько ещё не сделано. То, что не вышло, сюда не входит." },
            "failed_clips": { "type": "integer", "description": "У скольких клипов не вышло: файл показывают без улучшения. У proxies этого нет." },
            "unmeasured": {
                "type": "integer",
                "description": "Только у proxies: о скольких файлах ещё не решили, нужна ли им копия.",
            },
        },
        "required": ["what", "ready", "missing"],
    });
    Telling {
        id: PROGRESS,
        summary: "Что готово впрок для монтажа, который показывает окно, а без окна — для того, о котором просили последним. Не просили ни о чём или готовить нечего — числа нули.",
        input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        output: json!({ "type": "array", "items": kind }),
        rights: &[Right::ReadTelemetry],
        acts_on: ActsOn::Whole,
        refusals: &[],
    }
}

/// Описание чтения `cache.clips`.
pub(super) fn clips() -> Telling {
    let clip = json!({
        "type": "object",
        "properties": {
            "clip": { "type": "string", "description": "Номер клипа." },
            "what": kinds(),
            "ready": { "type": "number", "description": "Готовая доля, от нуля до единицы." },
            "state": {
                "enum": ["ready", "working", "waiting", "failed"],
                "description": "failed — с этим файлом не вышло, и показывают его как есть. waiting — очередь ещё не дошла.",
            },
        },
        "required": ["clip", "what", "ready", "state"],
    });
    Telling {
        id: CLIPS,
        summary: "Как идут дела у клипов, которые просили убрать шум, прибавить деталей или сделать кадры плавными: того монтажа, о котором говорит cache.progress.",
        input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        output: json!({ "type": "array", "items": clip }),
        rights: &[Right::ReadProject],
        acts_on: ActsOn::Whole,
        refusals: &[],
    }
}
