//! Пробы: чем эта видеокарта пишет ролики, годится ли запись, которую описал владелец, и трудно ли разбирается файл.
//!
//! Приговор ложится на диск и живёт долго, поэтому выносит его только помощник, который сам видел отказ кодера. Всё остальное — полный диск, потерянная
//! видеокарта, остановка — уходит ошибкой и о записи не говорит ничего.
use super::helper::{Failure, Orders, recipe_failure};
use crate::{
    cache_folder::cache_home,
    file_paces::{FileNote, FilePaces},
    format_trials::{FormatTrials, Verdict},
    recipe_check::{self, Answer},
    refusal::EngineRefusal,
};
use media_engine::{
    Gpu,
    films::{FilmFormat, FilmRecipe, FilmStyle, Judged, try_format, try_recipe},
    proxies::file_pace,
    time::MediaTime,
};
use std::{io, path::Path};

/// Пробует формат и кладёт приговор туда, где его ждёт окно.
pub(super) fn measure(
    gpu: &Gpu,
    format: FilmFormat,
    orders: &Orders,
    report: &mut dyn FnMut(f32),
) -> Result<(), Failure> {
    let style = FilmStyle {
        format,
        ..FilmStyle::default()
    };
    let verdict = match try_format(gpu, cache_home(), style, &orders.is_cancelled, report)? {
        Judged::Works(trial) => Verdict::Works(trial),
        Judged::Unfit(error) => {
            eprintln!("cache: формат {} не годится: {error}", format.key());
            Verdict::Fails
        }
    };
    let trials = FormatTrials::of_card(&gpu.card());
    trials.record(format, verdict).map_err(not_saved)
}

/// Пробует запись, которую описал владелец. Ответ ждёт окно.
pub(super) fn check(
    gpu: &Gpu,
    recipe: &FilmRecipe,
    orders: &Orders,
    report: &mut dyn FnMut(f32),
) -> Result<(), Failure> {
    let answer = match try_recipe(gpu, cache_home(), recipe, &orders.is_cancelled, report)? {
        Judged::Works(trial) => Answer::Works(trial),
        Judged::Unfit(error) => match recipe_failure(error) {
            Failure::Broken(why) => Answer::Unfit(why),
            // О записи это не говорит ничего.
            other @ (Failure::Cancelled | Failure::Skipped(_)) => return Err(other),
        },
    };
    recipe_check::keep(recipe, answer).map_err(not_saved)
}

pub(super) fn weigh_file(
    gpu: &Gpu,
    source: &Path,
    from: MediaTime,
    orders: &Orders,
    report: &mut dyn FnMut(f32),
) -> Result<(), Failure> {
    let pace = file_pace(gpu, source, from, &orders.is_cancelled, report)?;
    let note = pace.map_or(FileNote::NeedsNoProxy, FileNote::Takes);
    let mut paces = FilePaces::of_card(&gpu.card());
    paces.remember(source, note).map_err(not_saved)
}

/// Проба прошла, а ответ на диск не лёг.
fn not_saved(error: io::Error) -> Failure {
    eprintln!("cache: ответ пробы не записан: {error}");
    Failure::Broken(EngineRefusal::NotWritten.into())
}
