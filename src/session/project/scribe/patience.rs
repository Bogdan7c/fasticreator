//! Сколько ждать запись, которой диск не отвечает, и что при этом слышит человек.
//!
//! Медленный диск — ещё не мёртвый, и запись, которая никому не мешает, пишется сколько угодно. Но если её конца ждут — чтобы сохранить снова или чтобы уйти, — срок у неё есть. Вышел — человеку
//! говорят, что диск молчит и где лежит его работа, а мешать она перестаёт.
use super::{
    super::{
        PLACE_ANSWERS_WITHIN, Work, aside::NotSafe, names::Spot,
        saving::Saving,
    },
    Desk, Told,
};
use crate::saving::SaveReason;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// Что сказать человеку, пока диск под файлом молчит.
#[derive(Debug)]
pub struct SilentDisk {
    /// Куда писали.
    pub spot: Spot,
    /// Где работа лежит сейчас. Надёжного места не нашлось — почему.
    pub kept: Result<PathBuf, NotSafe>,
    pub then: ThenWhat,
}

/// Что будет дальше с записью, которой диск не ответил.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThenWhat {
    /// Её ждут и дальше, или её место уже занимает следующая.
    GoesOn,
    /// От неё отступились: её ждали, чтобы расстаться с проектом.
    LetsGo,
}

/// Ждут ли конца записи, чтобы расстаться с проектом. Говорит об этом окно, а смотрит писарь.
#[derive(Debug, Clone, Default)]
pub(super) struct Leaves(Arc<AtomicBool>);

impl Leaves {
    pub fn begins(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_over(&self) {
        self.0.store(false, Ordering::Release);
    }

    fn is_waiting(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Присмотр за одной записью.
pub(super) struct Watch {
    saving: Arc<Saving>,
    reason: SaveReason,
    since: Instant,
    is_told: bool,
}

impl Watch {
    pub fn over(saving: &Arc<Saving>, reason: SaveReason) -> Self {
        Self {
            saving: saving.clone(),
            reason,
            since: Instant::now(),
            is_told: false,
        }
    }
}

impl Desk {
    /// Отступились ли от записи: она молчит дольше срока, а за ней стоит другое дело или человек хочет уйти. Первым отступиться мог и другой: чужая программа, которой она тоже мешала.
    pub(super) fn is_given_up(&mut self, watch: &mut Watch) -> bool {
        let saving = watch.saving.clone();
        if self.home.has_given_up_on(&saving) {
            return true;
        }
        if watch.since.elapsed() < self.home.writes_end_within() {
            return false;
        }
        let leaves = self.leaves.is_waiting();
        // Одно дело — сама эта запись.
        let is_in_the_way = leaves || self.unfinished.load(Ordering::Acquire) > 1;
        if is_in_the_way && self.home.turn() != saving.turn {
            // Проект уже другой, и ядро этой записи не ждёт. Ляжет она в свой файл или нет, нынешнему всё равно.
            return true;
        }
        let is_given_up =
            is_in_the_way && self.home.gives_up_on_silent_write(&self.host, saving.turn);
        // О счёте номеров и об автосохранении, которого никто не ждёт, не говорят: человек о них не просил.
        let is_worth_telling =
            !saving.is_counter() && (is_given_up || watch.reason == SaveReason::User);
        if is_worth_telling && !std::mem::replace(&mut watch.is_told, true) {
            let silent = SilentDisk {
                spot: saving.spot(),
                kept: self.keep_now(),
                then: match is_given_up && leaves {
                    true => ThenWhat::LetsGo,
                    false => ThenWhat::GoesOn,
                },
            };
            (self.tell)(Told::DiskIsSilent(silent));
        }
        is_given_up
    }

    /// Бережёт работу прямо сейчас, не дожидаясь срока и не глядя, просил ли человек о страховочных копиях: пока диск под файлом молчит, другого места у неё нет.
    fn keep_now(&self) -> Result<PathBuf, NotSafe> {
        let work = Arc::new(Work::of(&self.host, &self.home));
        let kept = self.home.keep_safe(&work, &|| PLACE_ANSWERS_WITHIN);
        self.home.becomes_homeless(work.turn, kept.is_err());
        kept.map(|copy| copy.path().to_owned())
    }
}
