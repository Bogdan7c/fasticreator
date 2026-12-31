//! Чтение `stabilize.progress`: как идёт изучение камеры у клипа и чем кончилось.
use super::{
    known::{KnownSteady, SteadyState},
    study::{ask_of, numbers_of},
};
use crate::{engine::ports::input, model::ids::ClipId, session::works::craft::Telling};
use kernel::{Reading, ReadingAsked};
use operations::{reasons::CLIP_NOT_FOUND, wire::ids::Ref};
use protocol::{ActsOn, Refusal, Right};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const PROGRESS: &str = "stabilize.progress";

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProgressInput {
    clip: Ref<ClipId>,
}

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Stand {
    /// Начнётся сама, когда дойдёт очередь.
    Queued,
    Working,
    Ready,
    /// Убрать тряску не вышло: клип показывают, как он снят.
    Failed,
}

#[derive(Serialize, JsonSchema)]
struct SteadyProgress {
    state: Stand,
    /// Готовая доля, от нуля до единицы.
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<f32>,
    #[serde(flatten)]
    path: PathNumbers,
    /// Почему не вышло.
    #[serde(skip_serializing_if = "Option::is_none")]
    refusal: Option<Refusal>,
}

/// Числа готового пути.
#[derive(Default, Serialize, JsonSchema)]
pub(super) struct PathNumbers {
    /// Во сколько раз приближена картинка, чтобы не было видно краёв.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f64>,
    /// Какого приближения не хватило, чтобы кадр стоял на месте: пока его нет, камера плывёт. Не названо — вышло то, о чём просили.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold_zoom: Option<f64>,
    /// На какой доле кадров держаться было не за что: путь камеры там угадан по соседним.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unseen: Option<f64>,
}

pub(super) fn described() -> Telling {
    Telling {
        id: PROGRESS,
        summary: "Как идёт изучение камеры у клипа, у которого убирают тряску: ждёт, идёт и сколько готово, готово или почему не вышло. У готового сказано, насколько пришлось \
                  приблизить картинку и хватило ли этого. Пусто — стабилизация у клипа выключена или его файла нет на месте.",
        input: input::schema_of::<ProgressInput>(),
        output: input::schema_of::<Vec<SteadyProgress>>(),
        rights: &[Right::ReadProject],
        acts_on: ActsOn::OneVariant,
        refusals: &[CLIP_NOT_FOUND],
    }
}

pub(super) fn read(asked: &ReadingAsked<'_>, known: &KnownSteady) -> Result<Reading, Refusal> {
    let ProgressInput { clip } = input::read(asked.input)?;
    // Считать нечего — и рассказать не о чем: отказ здесь ни к чему.
    let ask = ask_of(&asked.frozen, clip)?.ok();
    let progress = ask.map(|ask| {
        let state = known.state_of(&ask.into(), &asked.frozen.knowledge);
        let plain = |state, progress| SteadyProgress {
            state,
            progress,
            path: PathNumbers::default(),
            refusal: None,
        };
        match state {
            SteadyState::Queued => plain(Stand::Queued, None),
            SteadyState::Working(share) => plain(Stand::Working, Some(share)),
            SteadyState::Ready(path) => SteadyProgress {
                path: numbers_of(&path),
                ..plain(Stand::Ready, Some(1.0))
            },
            SteadyState::Failed(error) => SteadyProgress {
                refusal: Some(input::engine_failed(&error)),
                ..plain(Stand::Failed, None)
            },
        }
    });
    Ok(Reading {
        items: json!(progress.into_iter().collect::<Vec<_>>()),
        next: None,
    })
}
