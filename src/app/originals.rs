//! Кнопка «Original»: выбранный отрезок показывается ровно таким, каким его отдаст экспорт, — из
//! исходных файлов, в полном размере, мимо кеша.
//!
//! Режим не трогает ни документ, ни отмену, ни выделение: он меняет только то, откуда плеер берёт
//! кадры. Кадр на паузе всегда рисуется вживую и потому точен сразу. Для плавного проигрывания
//! отрезок готовится на отдельной полке. Любая правка возвращает обычный показ: проверяли уже не то.
use super::{EditorApp, frame_desk::FrameJob, window_controller::SeenVersion};
use crate::{
    cache_making::FramesShelf,
    engine::to_media_time,
    model::time::{Time, TimeRange},
    state::{
        originals::{OriginalsCheck, OriginalsWork},
        player::{PlayOrder, TransportAction},
        ready_strip::{Readiness, ReadyStrip},
    },
};
use media_engine::{
    films::{FilmQuality, FilmStyle},
    playback::ReadyFrames,
    stacks::{StackOrder, StackPrint, StackShelf, Survey},
    timeline::PixelSize,
};

const NOTHING_TO_CHECK: &str = "There is nothing to check here.";

pub(super) struct OriginalsDesk {
    shelf: StackShelf,
    check: Option<Check>,
}

struct Check {
    range: TimeRange,
    version: SeenVersion,
    /// Проиграть, как только всё будет готово. Снимается, если пользователь занялся своим.
    plays_when_ready: bool,
    /// Играл ли отрезок в прошлом кадре окна.
    was_running: bool,
}

/// Кусок отрезка и его отпечаток.
struct Piece {
    part: i64,
    print: StackPrint,
    range: TimeRange,
}

impl OriginalsDesk {
    pub(super) const fn new(shelf: StackShelf) -> Self {
        Self { shelf, check: None }
    }

    pub(super) fn close(&mut self) {
        self.check = None;
    }

    /// Монтаж разобран заново или лёг новый ролик: прежние могли устареть.
    pub(super) fn review(&self, survey: Option<&Survey>) {
        if let Some(survey) = survey {
            self.shelf.keep_needed(survey);
        }
    }

    pub(super) fn look_at_disk(&self) {
        self.shelf.look_again();
    }

    pub(super) const fn shelf(&self) -> &StackShelf {
        &self.shelf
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

    /// Чем плеер пользуется вместо исходных файлов.
    pub(super) fn ready_frames(&self) -> ReadyFrames {
        if self.checks_originals() {
            return ReadyFrames::WhilePlaying(self.originals.shelf.clone());
        }
        let frames = self.workspace.settings().render_cache.frames;
        if frames == crate::workspace::FrameChoice::Off {
            ReadyFrames::Ignored
        } else {
            ReadyFrames::Shown(self.frames_ahead.shelf().clone())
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

    fn pieces_to_check(&self) -> Vec<Piece> {
        let Some(check) = &self.originals.check else {
            return Vec::new();
        };
        let parts = self.frames_ahead.parts_within(check.range);
        let pieces = parts.filter_map(|part| {
            Some(Piece {
                part: part.number,
                print: part.whole()?,
                range: super::frame_desk::project_range(part.range),
            })
        });
        pieces.collect()
    }

    /// Следующий кусок отрезка, которого ещё нет на полке.
    pub(super) fn next_original(&self, style: FilmStyle) -> Option<FrameJob> {
        let size = self.controller.document().settings().frame_size();
        let mut pieces = self.pieces_to_check().into_iter();
        let is_doable = |piece: &Piece| {
            !self.originals.shelf.has(piece.print)
                && !self.cache_desk.has_failed_frames(piece.print, style.format)
        };
        let piece = pieces.find(is_doable)?;
        let order = StackOrder {
            part: piece.part,
            print: piece.print,
            size: PixelSize {
                width: size.width(),
                height: size.height(),
            },
            // Проверяют цвет: на качестве здесь не экономят.
            style: FilmStyle {
                quality: FilmQuality::High,
                ..style
            },
        };
        Some(FrameJob::Render(FramesShelf::Originals, order))
    }

    pub(super) fn wants_original(&self, print: StackPrint) -> bool {
        // Пока монтаж разбирают, решать рано.
        self.checks_originals()
            && (self.frames_ahead.survey().is_none()
                || self
                    .pieces_to_check()
                    .iter()
                    .any(|piece| piece.print == print))
    }

    /// Раз в кадр: ведёт проверку. `rendering` — что пишут сейчас и какая доля готова.
    pub(super) fn follow_originals(
        &mut self,
        rendering: Option<(StackPrint, f32)>,
        style: FilmStyle,
    ) -> Option<ReadyStrip> {
        let pieces = self.pieces_to_check();
        let Some(check) = &self.originals.check else {
            self.state.originals = None;
            return None;
        };
        let range = check.range;
        let mut strip = ReadyStrip::default();
        let (mut done, mut has_lost) = (0.0, false);
        for piece in &pieces {
            let share = rendering.filter(|(print, _)| *print == piece.print);
            let readiness = if self.originals.shelf.has(piece.print) {
                done += 1.0;
                Readiness::Ready
            } else if let Some((_, share)) = share {
                done += share;
                Readiness::Rendering(share)
            } else if self.cache_desk.has_failed_frames(piece.print, style.format) {
                has_lost = true;
                continue;
            } else {
                Readiness::Waiting
            };
            strip.add(piece.range, readiness);
        }
        let count = pieces.len() as f32;
        let work = if has_lost {
            OriginalsWork::Failed
        } else if !pieces.is_empty() && done >= count {
            OriginalsWork::Ready
        } else {
            OriginalsWork::Rendering(done / count.max(1.0))
        };
        self.state.originals = Some(OriginalsCheck { range, work });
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
        let was_running = std::mem::replace(&mut check.was_running, is_running);
        if is_running {
            // Уже смотрит сам.
            check.plays_when_ready = false;
            return;
        }
        let starts = check.plays_when_ready && is_ready;
        let repeats = was_running && loops && position >= check.range.end();
        if starts || repeats {
            check.plays_when_ready = false;
            let range = check.range;
            self.apply_transport_action(TransportAction::Play(PlayOrder::over(range)));
        }
    }

    /// Пробел внутри проверяемого отрезка играет до его конца, а не до конца монтажа.
    pub(super) fn keep_within_check(&mut self, action: TransportAction) {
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
