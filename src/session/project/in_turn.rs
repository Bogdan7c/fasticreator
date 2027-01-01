//! Запись по просьбе ждёт записи, которую проект начал сам, и что делать, когда работе негде лежать.
use super::{
    home::{NotBegun, Place, ProjectHome, whole},
    names::{ChosenFile, Destination},
    saving::Saving,
};
use crate::model::window_view::WindowView;
use kernel::{Cause, Host, ProjectTurn};
use protocol::FileState;
use std::{
    sync::PoisonError,
    time::{Duration, Instant},
};

/// Просьба сохранить, которую нажали, пока проект пишут. Отдают её писарю сразу: окно могут свернуть в тот же миг, и кадра, который о ней вспомнил бы, уже не будет.
#[derive(Debug)]
pub struct NextSave {
    pub to: Where,
    /// О каком проекте просили.
    pub about: ProjectTurn,
    /// Как на него смотрели.
    pub view: WindowView,
    pub cause: Cause,
    pub asked_at: Instant,
}

/// Куда сохранить, когда кончится нынешняя запись.
#[derive(Debug)]
pub enum Where {
    /// Туда, где проект будет жить к тому мигу.
    Home,
    /// Сюда: место человек уже назвал.
    Chosen(ChosenFile),
}

/// Сколько просьба сохранить ждёт записи, которую проект начал сам. Не настройка: исправный диск пишет и большой проект за секунды, а зависший не отпустил бы просившего
/// никогда.
pub(super) const OWN_WRITE_ENDS_WITHIN: Duration = Duration::from_secs(10);

impl ProjectHome {
    /// Начинает запись, а своей же прежней дожидается: «занято» от собственного автосохранения просившему ничего не говорит. Диск под ней завис — ждут не дольше срока.
    pub(super) fn begin_save_in_turn(
        &self,
        host: &Host,
        to: &Destination,
        about: ProjectTurn,
        view: Option<WindowView>,
        cause: &Cause,
    ) -> Result<Saving, NotBegun> {
        let until = Instant::now() + OWN_WRITE_ENDS_WITHIN;
        loop {
            let seen = whole(&self.0.place).ended;
            match self.begin_save(host, to.clone(), about, view, cause.clone()) {
                Err(NotBegun::Busy) if self.waits_for_write(about, seen, until) => {}
                done => return done,
            }
        }
    }

    /// Ждёт конца записи, которая шла, когда кончившихся было `seen`. `false` — не дождались.
    fn waits_for_write(&self, about: ProjectTurn, seen: u64, until: Instant) -> bool {
        let place = whole(&self.0.place);
        let left = until.saturating_duration_since(Instant::now());
        let goes_on = |place: &mut Place| place.turn == about && place.ended == seen;
        let waited = self.0.write_ended.wait_timeout_while(place, left, goes_on);
        let (_place, over) = waited.unwrap_or_else(PoisonError::into_inner);
        !over.timed_out()
    }

    /// То же, а что записывалось, неважно. `false` — диск держит запись дольше срока.
    pub(super) fn waits_for_any_write(&self, host: &Host, about: ProjectTurn) -> bool {
        let seen = whole(&self.0.place).ended;
        // Запись могла кончиться и до этого взгляда: тогда ждать нечего.
        host.file_state() != FileState::Saving
            || self.waits_for_write(about, seen, Instant::now() + OWN_WRITE_ENDS_WITHIN)
    }

    /// Нашлось ли место страховочной копии. Отвечает, как было до этого.
    pub(super) fn becomes_homeless(&self, turn: ProjectTurn, is_homeless: bool) -> bool {
        let mut place = whole(&self.0.place);
        match place.turn == turn {
            true => std::mem::replace(&mut place.is_homeless, is_homeless),
            false => is_homeless,
        }
    }

    /// Лежит ли последняя работа в одной памяти программы: в файле её нет, а копию класть негде. Отказался человек от копий сам — это его выбор, и напоминать о нём незачем.
    pub fn is_homeless(&self, host: &Host) -> bool {
        let is_known = whole(&self.0.place).is_homeless;
        is_known && self.safety_copies().is_on && self.has_work(host)
    }
}
