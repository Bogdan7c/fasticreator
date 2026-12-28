//! Страницы одного списка.
//!
//! Между двумя страницами документ правят, работу принимают, ветки убирают. Место в списке само по себе ничего не значит: в
//! другом списке под ним стоит другая строка, и одни пропали бы, а другие пришли дважды. Поэтому продолжение помнит, о чём был
//! список, и читают его дальше о том же самом. А нельзя — отказывают: начинать надо сначала.
//!
//! Способа два. Список, посчитанный по версиям, называют эти версии ([`Paging`]). Список, у строк которого есть свои номера,
//! продолжают от последней прочитанной ([`after_last`]): новые строки места тогда не сдвигают.
use crate::reasons;
use operations::page_of;
use protocol::{Page, Refusal, RefusalCode};
use std::ops::Range;

/// Клиенту продолжение — просто строка, поэтому числа в нём разделяет первый попавшийся знак.
const SEPARATOR: char = ':';

/// Просьба о странице списка, который называют `N` чисел.
pub(super) struct Paging<const N: usize> {
    /// Та же просьба, но о месте в самом списке.
    pub page: Option<Page>,
    /// Список, который читают. `None` — страница первая, и списка ещё не выбрали.
    pub about: Option<[u64; N]>,
}

impl<const N: usize> Paging<N> {
    pub fn of(page: Option<&Page>) -> Result<Self, Refusal> {
        let after = page.and_then(|page| page.after.as_deref());
        let Some(after) = after else {
            return Ok(Self {
                page: page.cloned(),
                about: None,
            });
        };
        let (place, about) = after.split_once(SEPARATOR).ok_or_else(broken)?;
        let about = about.split(SEPARATOR).map(str::parse);
        let about: Vec<u64> = about.collect::<Result<_, _>>().map_err(|_| broken())?;
        let page = page.map(|page| Page {
            after: Some(place.to_owned()),
            ..page.clone()
        });
        Ok(Self {
            page,
            about: Some(about.try_into().map_err(|_| broken())?),
        })
    }

    /// Тот ли это список. `next` — место, с которого его продолжат: вместе с ним клиент уносит и о чём он был.
    pub fn go_on(&self, about: [u64; N], next: Option<String>) -> Result<Option<String>, Refusal> {
        if self.about.is_some_and(|known| known != about) {
            return Err(moved());
        }
        let about = about.map(|number| number.to_string());
        let about = about.join(&SEPARATOR.to_string());
        Ok(next.map(|place| format!("{place}{SEPARATOR}{about}")))
    }
}

/// Страница списка, строки которого узнают по номерам. `place_after` говорит, с какого места идёт всё, что после строки с таким
/// номером.
pub(super) fn after_last<Row>(
    rows: &[Row],
    page: Option<&Page>,
    number: impl Fn(&Row) -> u64,
    place_after: impl Fn(u64) -> Result<usize, Refusal>,
) -> Result<(Range<usize>, Option<String>), Refusal> {
    let after = page.and_then(|page| page.after.as_deref());
    let place = match after {
        Some(last) => Some(place_after(last.parse().map_err(|_| broken())?)?),
        None => None,
    };
    let page = page.map(|page| Page {
        after: place.map(|place| place.to_string()),
        ..page.clone()
    });
    let (shown, next) = page_of(rows.len(), page.as_ref())?;
    let last = rows[shown.clone()].last().filter(|_| next.is_some());
    Ok((shown, last.map(|row| number(row).to_string())))
}

fn broken() -> Refusal {
    Refusal::new(RefusalCode::Malformed)
        .because(operations::reasons::PAGE_BROKEN)
        .in_field("after")
}

/// Прежнего списка больше нет.
pub(super) fn moved() -> Refusal {
    Refusal::new(RefusalCode::Conflict)
        .because(reasons::PAGE_MOVED)
        .in_field("after")
}

/// Версии продолжения ядро уже забыло: клиент её не называл, и говорить ему о ней нечего.
pub(super) fn moved_if_forgotten(refusal: Refusal) -> Refusal {
    if refusal.reason.as_deref() == Some(reasons::REVISION_FORGOTTEN) {
        moved()
    } else {
        refusal
    }
}
