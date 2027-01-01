//! Кнопка «Original»: выбранный отрезок показывается ровно таким, каким его отдаст экспорт, — из
//! исходных файлов, в полном размере, мимо кеша.
//!
//! Режим не трогает ни документ, ни отмену, ни выделение: он меняет только то, откуда плеер берёт
//! кадры. Кадр на паузе всегда рисуется вживую и потому точен сразу. Для плавного проигрывания
//! отрезок готовится на отдельной полке. Любая правка возвращает обычный показ: проверяли уже не то.
use super::{EditorApp, window_controller::SeenVersion};
use crate::{
    engine::{
        ahead::frames::{FramesPlan, FramesShelf, OriginalState, Strip, merged},
        to_media_time,
    },
    model::time::{Time, TimeRange},
    session::services::ahead::told::rendering,
    state::{
        originals::{OriginalsCheck, OriginalsWork},
        player::{PlayOrder, TransportAction},
        ready_strip::ReadyStrip,
    },
};
use media_engine::time::MediaRange;
use std::sync::Arc;

const NOTHING_TO_CHECK: &str = "There is nothing to check here.";

/// Идёт ли проверка и чего. Сами кадры рисует служба `cache.prepare`: ей говорят только, какой отрезок на проверке.
#[derive(Default)]
pub(super) struct OriginalsDesk {
    check: Option<Check>,
}

struct Check {
    range: TimeRange,
    version: SeenVersion,
    /// Проиграть, как только всё будет готово. Снимается, если пользователь занялся своим.
    plays_when_ready: bool,
    /// Играл ли отрезок в прошлом кадре окна.
    was_running: bool,
    /// Что о нём сказал последний план этой версии монтажа. `None` — её ещё разбирают.
    counted: Option<Counted>,
}

/// Отрезок в одном плане. Пока план прежний, считать заново нечего.
struct Counted {
    plan: Arc<FramesPlan>,
    strip: Strip,
    /// Сколько кусков лежит на полке: не посчитано, а записано до конца.
    ready: usize,
    count: usize,
    has_lost: bool,
}

impl Counted {
    fn of(plan: Arc<FramesPlan>, range: MediaRange) -> Self {
        let count_of = |state| {
            let parts = plan.within(range);
            parts.filter(|part| part.original == state).count()
        };
        Self {
            strip: merged(plan.originals_readiness(range, None)),
            ready: count_of(OriginalState::Ready),
            count: plan.within(range).count(),
            has_lost: count_of(OriginalState::Failed) > 0,
            plan,
        }
    }

    /// `share` — готовая доля куска, который рисуют прямо сейчас. Сколько бы она ни была, готов он, только когда ляжет на полку. `is_settled` — не пересчитывают ли это прямо сейчас:
    /// тогда прежнему итогу не верят, полку могли и почистить.
    fn work(&self, share: f32, is_settled: IsSettled) -> OriginalsWork {
        if is_settled == IsSettled::No {
            self.progress(share)
        } else if self.has_lost {
            OriginalsWork::Failed
        } else if self.count > 0 && self.ready == self.count {
            OriginalsWork::Ready
        } else {
            self.progress(share)
        }
    }

    fn progress(&self, share: f32) -> OriginalsWork {
        let done = self.ready as f32 + share;
        OriginalsWork::Rendering((done / self.count.max(1) as f32).min(1.0))
    }
}

/// Досчитан ли план монтажа, который на экране.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IsSettled {
    Yes,
    No,
}

impl OriginalsDesk {
    pub(super) fn close(&mut self) {
        self.check = None;
    }

    /// Какой отрезок проверяют.
    pub(super) fn range(&self) -> Option<MediaRange> {
        let range = self.check.as_ref()?.range;
        let (start, end) = (to_media_time(range.start()), to_media_time(range.end()));
        Some(MediaRange::new(start, end))
    }
}

impl EditorApp {
    pub(super) const fn checks_originals(&self) -> bool {
        self.originals.check.is_some()
    }

    /// Монтаж поправили: проверяли уже не его.
    pub(super) fn leave_outdated_check(&mut self) {
        let version = self.controller.seen_version();
        let check = self.originals.check.as_ref();
        if check.is_some_and(|check| check.version != version) {
            self.originals.close();
        }
    }

    pub(super) fn toggle_originals(&mut self) {
        if self.checks_originals() {
            self.originals.close();
            return;
        }
        let Some(range) = self.range_to_check() else {
            return self.state.notify(NOTHING_TO_CHECK);
        };
        let playhead = self.state.player.playhead();
        if playhead < range.start() || playhead >= range.end() {
            self.apply_transport_action(TransportAction::Seek(range.start()));
        }
        let settings = self.workspace.settings().originals;
        self.originals.check = Some(Check {
            range,
            version: self.controller.seen_version(),
            plays_when_ready: settings.play_when_ready,
            was_running: false,
            counted: None,
        });
    }

    /// Выделенный отрезок, иначе выделенные клипы, иначе немного вокруг плейхеда.
    fn range_to_check(&self) -> Option<TimeRange> {
        let document = self.controller.document();
        let content = document.content_duration();
        if let Some(range) = self.selected_range() {
            return Some(range);
        }
        let clips = self.state.selection().clips().iter();
        let clips = clips.filter_map(|clip| document.clip(*clip));
        let around = clips.map(|clip| clip.timeline()).reduce(|one, other| {
            TimeRange::assume(one.start().min(other.start()), one.end().max(other.end()))
        });
        around.or_else(|| {
            let length = self.workspace.settings().originals.length().ticks();
            // У краёв монтажа отрезок сдвигается, а не укорачивается.
            let latest = (content.ticks() - length).max(0);
            let start = (self.edit_point().ticks() - length / 2).clamp(0, latest);
            let end = (start + length).min(content.ticks());
            TimeRange::new(Time::from_ticks(start), Time::from_ticks(end)).ok()
        })
    }

    /// Раз в кадр: ведёт проверку и отдаёт её полосу. `None` — ничего не проверяют.
    pub(super) fn follow_originals(&mut self) -> Option<ReadyStrip> {
        let version = self.version_of_frames();
        let range = self.originals.range();
        let (Some(check), Some(range)) = (&mut self.originals.check, range) else {
            self.state.originals = None;
            return None;
        };
        let known = self.engine_ports.ahead();
        // Верят только досчитанному плану этой самой версии: прежний назвал бы готовым то, чего в монтаже уже нет.
        let plan = known.frames.settled();
        let plan = plan.filter(|plan| plan.version() == Some(&version));
        let is_settled = if plan.is_some() {
            IsSettled::Yes
        } else {
            IsSettled::No
        };
        let is_new = |plan: &Arc<FramesPlan>| {
            let counted = check.counted.as_ref();
            counted.is_none_or(|counted| !Arc::ptr_eq(&counted.plan, plan))
        };
        if let Some(plan) = plan.filter(is_new) {
            check.counted = Some(Counted::of(plan, range));
        }
        let mut strip = ReadyStrip::default();
        let mut work = OriginalsWork::Rendering(0.0);
        if let Some(counted) = &check.counted {
            let now = rendering(&known.preparing, FramesShelf::Originals);
            strip.rendering = now.and_then(|(order, share)| {
                Some((counted.plan.checked_place_of(&order, range)?, share))
            });
            strip.settled = Arc::clone(&counted.strip);
            let share = strip.rendering.map_or(0.0, |(_, share)| share);
            work = counted.work(share, is_settled);
        }
        self.state.originals = Some(OriginalsCheck {
            range: check.range,
            work,
        });
        self.play_check(work == OriginalsWork::Ready);
        Some(strip)
    }

    /// Проигрывает готовый отрезок и повторяет его, пока не остановят.
    fn play_check(&mut self, is_ready: bool) {
        let loops = self.workspace.settings().originals.repeat;
        let is_running = self.playback.is_running();
        let position = self.state.player.playhead();
        let Some(check) = &mut self.originals.check else {
            return;
        };
        if self.voice.is_some() {
            // Пока человек говорит, отрезок не играет сам и не повторяется: повтор оборвал бы запись на полуслове. После неё всё как было.
            (check.was_running, check.plays_when_ready) = (false, false);
            return;
        }
        let was_running = std::mem::replace(&mut check.was_running, is_running);
        if is_running {
            // Уже смотрит сам.
            check.plays_when_ready = false;
            return;
        }
        // Повтор — тот же первый запуск: он ждёт готового, как и тот.
        check.plays_when_ready |= was_running && loops && position >= check.range.end();
        if check.plays_when_ready && is_ready {
            check.plays_when_ready = false;
            let range = check.range;
            self.apply_transport_action(TransportAction::Play(PlayOrder::over(range)));
        }
    }

    /// Пробел внутри проверяемого отрезка играет до его конца, а не до конца монтажа.
    pub(super) fn keep_within_check(&mut self, action: TransportAction) {
        // Под запись голоса монтаж играет дальше края отрезка: конец проверки — не конец фразы.
        if self.voice.is_some() {
            return;
        }
        let Some(check) = &mut self.originals.check else {
            return;
        };
        // Пользователь управляет плеером сам: включать проигрывание за него больше не нужно.
        check.plays_when_ready &= super::playback_bridge::changes_view_only(action);
        let playhead = self.state.player.playhead();
        let is_inside = check.range.start() <= playhead && playhead < check.range.end();
        let is_open_ended = matches!(action, TransportAction::Play(order) if order.until.is_none());
        if is_open_ended && is_inside && self.playback.is_running() {
            self.playback.stop_at(to_media_time(check.range.end()));
        }
    }
}

#[cfg(test)]
#[path = "originals_tests.rs"]
mod tests;
