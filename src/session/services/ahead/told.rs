//! Что служба `cache.prepare` рассказывает клиентам о готовом: чтения `cache.progress`, `cache.clips` и `cache.frames`.
use super::{edges::EdgesTally, turns::Preparing};
use crate::{
    engine::{
        ahead::{
            footage::{FootageKind, FootagePlan},
            frames::{FramesPlan, FramesShelf, Readiness, Verdict},
            proxies::ProxyPlan,
        },
        cache_kind::CacheKind,
        ports::input,
        to_project_time,
    },
    model::time::TimeRange,
    session::{services::media::cache::CacheShelf, works::craft::Telling},
};
use media_engine::{
    stacks::{StackOrder, StackPrint},
    time::MediaRange,
};
use operations::wire::{Wire as _, time::Span};
use protocol::{ActsOn, Right, Value};
use serde_json::json;

pub const PROGRESS: &str = "cache.progress";
pub const CLIPS: &str = "cache.clips";
pub const FRAMES: &str = "cache.frames";

const KINDS: [FootageKind; 3] = [FootageKind::Clean, FootageKind::Detail, FootageKind::Smooth];

/// По строке на каждый вид, по порядку работы.
pub(super) fn totals_of(
    edges: &EdgesTally,
    footage: &FootagePlan,
    proxies: &ProxyPlan,
) -> Vec<Value> {
    let mut totals = vec![edges_total(edges)];
    totals.extend(totals_of_footage(footage));
    totals.push(json!({
        "what": CacheKind::Proxies,
        "ready": proxies.ready(),
        "missing": proxies.missing(),
        "unmeasured": proxies.unmeasured(),
    }));
    totals
}

/// Такая же строка о краях кадров, у которых убирают тряску.
pub(super) fn edges_total(edges: &EdgesTally) -> Value {
    json!({
        "what": CacheKind::Edges,
        "ready": edges.ready,
        "missing": edges.waiting.len(),
        "failed": edges.failed,
        "unmeasured": edges.undecided,
    })
}

pub(super) fn totals_of_footage(footage: &FootagePlan) -> Vec<Value> {
    let footage = KINDS.iter().map(|kind| {
        let totals = footage.totals(*kind);
        json!({
            "what": kind.shelf(),
            "ready": totals.ready,
            "missing": totals.missing,
            "failed_clips": totals.hopeless_clips,
        })
    });
    footage.collect()
}

/// Такая же строка о готовых кадрах монтажа на экране.
pub(super) fn frames_total(plan: &FramesPlan) -> Value {
    json!({
        "what": CacheKind::Frames,
        "ready": plan.count(Verdict::Ready),
        "missing": plan.count(Verdict::Wanted),
        "unmeasured": plan.count(Verdict::Unweighed),
    })
}

/// Какие кадры рисуют на эту полку прямо сейчас и какая доля готова.
pub fn rendering(preparing: &Preparing, on: FramesShelf) -> Option<(StackOrder, f32)> {
    let running = preparing.running()?;
    let (shelf, order) = running.piece.drawn()?;
    (shelf == on).then_some((order, running.progress))
}

fn rendered_print(preparing: &Preparing, on: FramesShelf) -> Option<(StackPrint, f32)> {
    rendering(preparing, on).map(|(order, share)| (order.print, share))
}

/// По строке на каждый кусок, которого коснулась подготовка: сперва обычный показ, потом отрезок, который проверяют по исходникам.
pub fn frames_of(plan: &FramesPlan, preparing: &Preparing, cache: &CacheShelf) -> Vec<Value> {
    let obstacles = preparing.obstacles();
    let is_cache_full = preparing.is_cache_full(cache);
    let row = |shelf: FramesShelf, (range, readiness): (MediaRange, Readiness)| {
        let range = TimeRange::assume(to_project_time(range.start), to_project_time(range.end));
        let is_stuck = is_cache_full && shelf == FramesShelf::Playback;
        let (state, share) = match readiness {
            Readiness::Ready => ("ready", 1.0),
            Readiness::Rendering(share) => ("rendering", share),
            Readiness::Waiting if is_stuck => ("cache_full", 0.0),
            Readiness::Waiting => ("waiting", 0.0),
        };
        json!({
            "what": shelf.kind(),
            "range": Span::write(&range),
            "state": state,
            "ready": share,
        })
    };
    let playback = plan.readiness(rendered_print(preparing, FramesShelf::Playback));
    let playback = playback.into_iter();
    let playback = playback.map(|part| row(FramesShelf::Playback, part));
    let checked = obstacles.checks.map(|range| {
        let now = rendered_print(preparing, FramesShelf::Originals);
        plan.originals_readiness(range, now)
    });
    let checked = checked.into_iter().flatten();
    let checked = checked.map(|part| row(FramesShelf::Originals, part));
    playback.chain(checked).collect()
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
            "what": kind.shelf(),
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
        "enum": KINDS.map(FootageKind::shelf),
        "description": "clean-footage — файлы без шума, detailed-footage — с прибавленными деталями, smooth-frames — плавные кадры.",
    })
}

/// Описание чтения `cache.progress`.
pub(super) fn progress() -> Telling {
    let mut what = kinds();
    what["enum"] = json!([
        CacheKind::Edges,
        CacheKind::CleanFootage,
        CacheKind::DetailedFootage,
        CacheKind::SmoothFrames,
        CacheKind::Proxies,
        CacheKind::Frames,
    ]);
    what["description"] = json!(
        "То же, что в cache.clips, и ещё edges — края кадров, у которых убирают тряску, proxies — лёгкие копии файлов, frames — готовые кадры монтажа на экране."
    );
    let kind = json!({
        "type": "object",
        "properties": {
            "what": what,
            "ready": { "type": "integer", "description": "Сколько нужно монтажу и уже лежит в кеше: кадров у smooth-frames, кусков монтажа у frames, у остальных — кусков файлов." },
            "missing": { "type": "integer", "description": "Сколько ещё не сделано. То, что не вышло, сюда не входит." },
            "failed_clips": { "type": "integer", "description": "У скольких клипов не вышло: файл показывают без улучшения. У edges, proxies и frames этого нет." },
            "failed": { "type": "integer", "description": "Сколько кусков не вышло. Бывает только у edges: картинку там приближают сильнее." },
            "unmeasured": {
                "type": "integer",
                "description": "У edges — у скольких мест монтажа ещё ищут путь камеры: чего не хватает им, станет известно потом. У proxies — о скольких файлах ещё не решили, нужна ли им копия, у frames — о скольких кусках ещё не известно, успевает ли компьютер показать их вживую.",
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

/// Описание чтения `cache.frames`.
pub(super) fn frames() -> Telling {
    let part = json!({
        "type": "object",
        "properties": {
            "what": { "enum": [CacheKind::Frames, CacheKind::Originals], "description": "frames — для обычного показа, originals — для отрезка, который сейчас проверяют по исходникам." },
            "range": input::schema_of::<Span>(),
            "state": {
                "enum": ["ready", "rendering", "waiting", "cache_full"],
                "description": "cache_full — очередь стоит: кеш полон, и убирать из него больше нечего.",
            },
            "ready": { "type": "number", "description": "Готовая доля, от нуля до единицы." },
        },
        "required": ["what", "range", "state", "ready"],
    });
    Telling {
        id: FRAMES,
        summary: "Какие места монтажа, который показывает окно, нарисованы заранее и какие ждут очереди. Место, которое компьютер успевает рисовать сам, сюда не попадает. Окна нет — список пуст.",
        input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        output: json!({ "type": "array", "items": part }),
        rights: &[Right::ReadProject],
        acts_on: ActsOn::Whole,
        refusals: &[],
    }
}
