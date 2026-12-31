//! Чтения `masks.progress` и `tracking.surface.progress`: как идёт каждая маска клипа и накидка перед ним.
//!
//! Работы, которые начались сами, программа тоже находит в общем списке. Но у маски бывает и такое, о чём работы не скажут: её очередь не дошла, никто не велел начинать, она
//! готова давно или не вышла час назад.
use super::known_films::{FilmState, KnownFilms};
use crate::{
    engine::ports::input,
    model::ids::{ClipId, MaskId},
    session::works::{attention::Attention, craft::Telling},
};
use kernel::{Reading, ReadingAsked};
use operations::{
    reasons::CLIP_NOT_FOUND,
    wire::{Around, Wire as _, ids::Ref},
};
use protocol::{ActsOn, Refusal, Right};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const OF_MASKS: &str = "masks.progress";
const OF_COVERS: &str = "tracking.surface.progress";

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProgressInput {
    clip: Ref<ClipId>,
}

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Stand {
    /// Сама не начнётся: ждёт просьбы, нейросетей или того, чтобы её показали.
    Waiting,
    /// Начнётся сама, когда дойдёт очередь.
    Queued,
    Working,
    /// Стоит, пока идёт показ или экспорт, и продолжится сама.
    Paused,
    Ready,
    Failed,
}

#[derive(Serialize, JsonSchema)]
struct FilmProgress {
    /// Маска. У накидки её нет: она одна на клип.
    #[serde(skip_serializing_if = "Option::is_none")]
    mask: Option<Ref<MaskId>>,
    state: Stand,
    /// Готовая доля, от нуля до единицы.
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<f32>,
    /// Почему не вышло.
    #[serde(skip_serializing_if = "Option::is_none")]
    refusal: Option<Refusal>,
}

fn described(id: &'static str, summary: &'static str) -> Telling {
    Telling {
        id,
        summary,
        input: input::schema_of::<ProgressInput>(),
        output: input::schema_of::<Vec<FilmProgress>>(),
        rights: &[Right::ReadProject],
        acts_on: ActsOn::OneVariant,
        refusals: &[CLIP_NOT_FOUND],
    }
}

pub(super) fn of_masks() -> Telling {
    described(
        OF_MASKS,
        "Как идёт вырезание каждого предмета, отмеченного маской на этом клипе: ждёт, считается и сколько готово, стоит из-за показа или экспорта, готово или почему не вышло. О \
         маске, которую завели только что, узнают через мгновение.",
    )
}

pub(super) fn of_covers() -> Telling {
    described(
        OF_COVERS,
        "Известно ли уже, что проходит перед поверхностью, на которой лежит клип. Пусто — клип на поверхности не лежит или об этом не просит.",
    )
}

pub(super) fn read(
    asked: &ReadingAsked<'_>,
    known: &KnownFilms,
    attention: &Attention,
) -> Result<Reading, Refusal> {
    let ProgressInput { clip } = input::read(asked.input)?;
    let frozen = &asked.frozen;
    let names = input::no_names();
    let around = Around::new(&frozen.document, &names, &frozen.knowledge);
    let clip = input::field(clip, &around, "clip")?;
    let stands = attention.is_exporting() || attention.eyes_wait();
    let films = known.on_clip(frozen.project, (frozen.variant, clip));
    let films = films.into_iter().map(|(of, state)| {
        let (state, progress, refusal) = match state {
            FilmState::Waiting => (Stand::Waiting, None, None),
            FilmState::Queued if stands => (Stand::Paused, None, None),
            FilmState::Queued => (Stand::Queued, None, None),
            FilmState::Working(share) if stands => (Stand::Paused, Some(share), None),
            FilmState::Working(share) => (Stand::Working, Some(share), None),
            FilmState::Ready => (Stand::Ready, Some(1.0), None),
            FilmState::Failed(error) => (Stand::Failed, None, Some(input::engine_failed(&error))),
        };
        FilmProgress {
            mask: of.mask.as_ref().map(Ref::write),
            state,
            progress,
            refusal,
        }
    });
    Ok(Reading {
        items: json!(films.collect::<Vec<_>>()),
        next: None,
    })
}
