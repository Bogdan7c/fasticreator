//! Чтение `tracking.path`: где предмет был на кадрах, которые уже просмотрели, и насколько этому можно верить.
//!
//! В события путь не кладут: он большой и растёт много раз в секунду. Программа спрашивает, когда ей удобно, и называет, сколько находок у неё уже есть.
use super::known_paths::{KnownPaths, Seeker};
use crate::{engine::ports::input, session::works::craft::Telling};
use kernel::{Reading, ReadingAsked, reasons};
use operations::wire::{Wire as _, tracking::PathPoint};
use protocol::{ActsOn, JobId, Refusal, RefusalCode, Right};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const PATH: &str = "tracking.path";

/// Больше находок в одном ответе не бывает. Не настройка: это предел сообщения, а час видео — это сто тысяч кадров.
const POINTS_AT_MOST: usize = 2_000;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PathInput {
    /// Работа, которая ищет в этой ветке.
    job: JobId,
    /// Сколько находок у вас уже есть: `next` прошлого ответа. Не названо — с начала.
    #[serde(default)]
    from: usize,
}

#[derive(Serialize, JsonSchema)]
struct PathAnswer {
    /// Находки в том порядке, в каком их сделали: от рамки до конца, потом от рамки назад. Место отсчитано от первой рамки предмета, и у починки тоже. Место кадра во времени файла — в `from`.
    points: Vec<PathPoint>,
    /// С чем спросить в следующий раз.
    next: usize,
    /// Сколько нашли всего. Больше `next` — остальное не поместилось, спросите сразу.
    found: usize,
}

pub(super) fn described() -> Telling {
    Telling {
        id: PATH,
        summary: "Что поиск предмета или починка его пути уже нашли: место, размер, поворот, наклон и доверие на каждом просмотренном кадре. Когда поиск кончился, готовый \
                  путь читают у самого предмета, tracked_object.path.",
        input: input::schema_of::<PathInput>(),
        output: input::schema_of::<PathAnswer>(),
        rights: &[Right::ReadProject],
        acts_on: ActsOn::OneVariant,
        refusals: &[reasons::TRACKING_NOT_SEARCHING],
    }
}

pub(super) fn read(asked: &ReadingAsked<'_>, known: &KnownPaths) -> Result<Reading, Refusal> {
    let PathInput { job, from } = input::read(asked.input)?;
    let variant = asked.frozen.variant;
    let project = Some(asked.frozen.project);
    let seeker = Seeker {
        job,
        variant,
        project,
    };
    let found = known
        .found_by(seeker, from, POINTS_AT_MOST)
        .ok_or_else(|| {
            let refusal = Refusal::new(RefusalCode::NotFound);
            let refusal = refusal.because(reasons::TRACKING_NOT_SEARCHING);
            refusal.with("job", job.0)
        })?;
    let points: Vec<_> = found.points.iter().map(PathPoint::write).collect();
    let answer = PathAnswer {
        next: from.min(found.count) + points.len(),
        found: found.count,
        points,
    };
    Ok(Reading {
        items: json!(answer),
        next: None,
    })
}
