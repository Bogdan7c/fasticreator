//! Физика, посчитанная заранее и сохранённая файлом рядом с проектом.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`keep`] | `physics.keep`: досчитать и записать, и чтение `physics.kept` |
//! | [`forget`] | `physics.forget`: убрать файлы рядом с проектом, по просьбе и лишние |
//! | [`travel`] | `physics.move`: забрать их с собой, когда проект сохранили под другим именем |
//! | [`recorder`] | Кто считает и пишет: тот же расчёт, что и у показа |
//! | [`place`] | Чья это папка и на что ссылается проект |
//! | [`known`] | Что об этом помнят: окно спрашивает отсюда, без диска |
//!
//! Состояние, снимки и лента физики живут только в видеопамяти, и рисуют их оттуда же. Файл — единственное, ради чего ленту читают на процессор, и делает это сам расчёт, кусок за куском.
pub mod forget;
pub mod keep;
pub mod known;
pub mod place;
pub mod recorder;
pub mod travel;
pub mod waiting;

use crate::{
    engine::{refusal::EngineRefusal, solids::KeepFailure},
    session::works::{
        Served,
        craft::Occupation,
        drafts::not_written,
        underway::{Underway, left},
    },
};
use kernel::reasons;
use protocol::{Refusal, RefusalCode};
use std::path::Path;

/// Просит об этом человек, но идёт оно минутами: пробы эффектов и работа впрок ждать его не должны. Рука одна на всё, поэтому переезд дождётся записи, которую застал.
pub(super) const HAND: Occupation = Occupation::Ahead("physics");

pub(super) fn all() -> [Served; 3] {
    [
        Served::by(keep::Keep),
        Served::by(forget::Forget),
        Served::by(travel::Travel),
    ]
}

/// Подробности остаются хозяину: в них бывают слова драйвера и пути. `draft` — что писали.
fn refusal_of(failure: &KeepFailure, draft: &Path) -> Refusal {
    match failure {
        KeepFailure::Nothing => nothing_to_count(),
        KeepFailure::Stopped => left(),
        KeepFailure::Disk(error) => not_written(draft, error),
        KeepFailure::Broken | KeepFailure::Gone | KeepFailure::Card(_) => {
            eprintln!("Физика не записана: {failure}");
            let refusal = Refusal::new(RefusalCode::Failed).because(reasons::ENGINE_FAILED);
            refusal.with("why", EngineRefusal::Physics.name())
        }
    }
}

/// Спрашивает ядро, ещё ли нужна эта работа. Зовут прямо перед тем, чего не вернуть: «Стоп» и правку слышат и здесь, а не только между шагами расчёта.
fn confirmed(underway: &Underway<'_>) -> Result<(), Refusal> {
    underway.publish(Vec::new())
}

fn nothing_to_count() -> Refusal {
    Refusal::new(RefusalCode::NotFound).because(reasons::PHYSICS_NOTHING)
}
