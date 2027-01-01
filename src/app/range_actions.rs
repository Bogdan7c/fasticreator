//! Выделенный отрезок времени: установка краёв, переходы, проигрывание и вырезание.

use super::EditorApp;
use crate::editor::EditorCommand;
use crate::engine::{ahead::frames::Verdict, to_media_time};
use crate::model::ids::TrackId;
use crate::model::project::GapPolicy;
use crate::model::time::TimeRange;
use crate::session::services::ahead::{
    prepare::{PREPARE, PrepareInput},
    range::{FramesFor, FramesInput},
};
use crate::session::works::Ticket;
use crate::state::player::{PlayOrder, TransportAction};
use crate::ui::editor_request::RangeEdit;
use crate::workspace::FrameChoice;
use media_engine::time::MediaRange;
use operations::{
    place_name,
    wire::{Wire as _, time::Span},
};
use protocol::Place;

const NO_RANGE: &str = "Set the range first: I for the start, O for the end.";
pub(super) const FRAMES_ARE_OFF: &str =
    "Rendering ahead is off. Turn it on in Settings › Render cache.";
const NOTHING_TO_RENDER: &str = "There is nothing to render in this range.";
const ALREADY_RENDERED: &str = "This range is already rendered.";
const NO_CLIP_FOR_RANGE: &str = "Select a clip or move the playhead over one.";

impl EditorApp {
    /// Отрезок, который сейчас виден на таймлайне.
    pub(super) fn selected_range(&self) -> Option<TimeRange> {
        let content = self.controller.document().content_duration();
        self.state.timeline.range.within(content)
    }

    pub(super) fn edit_range(&mut self, edit: RangeEdit) {
        let playhead = self.edit_point();
        match edit {
            RangeEdit::SetStart => {
                self.state.mark_range_start(playhead);
            }
            RangeEdit::SetEnd => {
                self.state.mark_range_end(playhead);
            }
            RangeEdit::AroundClip => self.range_around_clip(),
            RangeEdit::Clear => self.state.timeline.range.clear(),
            RangeEdit::Render => self.render_range(),
            RangeEdit::GoToStart | RangeEdit::GoToEnd | RangeEdit::Play => {
                let Some(range) = self.selected_range() else {
                    self.state.notify(NO_RANGE);
                    return;
                };
                self.apply_transport_action(match edit {
                    RangeEdit::GoToStart => TransportAction::Seek(range.start()),
                    RangeEdit::GoToEnd => TransportAction::Seek(range.end()),
                    _ => TransportAction::Play(PlayOrder::over(range)),
                });
            }
        }
    }

    /// Просит приготовить кадры отрезка впрок, даже если компьютер успевает и без этого. Просьба та же, что у чужой программы, и видна она в общей полосе работ.
    fn render_range(&mut self) {
        if self.workspace.settings().render_cache.frames == FrameChoice::Off {
            return self.state.notify(FRAMES_ARE_OFF);
        }
        let Some(range) = self.selected_range() else {
            return self.state.notify(NO_RANGE);
        };
        let known = &self.engine_ports.ahead().frames;
        let (start, end) = (to_media_time(range.start()), to_media_time(range.end()));
        // Пока монтаж разбирают, верить прежнему рано: чего нет, то не нарисует и служба.
        if let Some(plan) = known.settled() {
            let mut parts = plan.within(MediaRange::new(start, end)).peekable();
            if parts.peek().is_none() {
                return self.state.notify(NOTHING_TO_RENDER);
            }
            // Служба кончит такую просьбу раньше, чем её покажет полоса, и кнопка казалась бы неживой.
            if parts.all(|part| part.verdict == Verdict::Ready) {
                self.state.notify(ALREADY_RENDERED);
            }
        }
        // Чем кончится, скажет полоса работ.
        let place = place_name(self.controller.place(), self.controller.variant());
        let _ = self.orders_frames_of(&place, range);
    }

    /// Просит готовые кадры этого места монтажа, который виден из `place`.
    pub(super) fn orders_frames_of(&mut self, place: &Place, range: TimeRange) -> Ticket {
        let place = place.clone();
        let input = PrepareInput {
            variant: Some(place.variant),
            frames: Some(FramesInput {
                range: Span::write(&range),
                sequence: place.sequence,
                look: place.look,
                format: place.format,
                purpose: FramesFor::Playback,
            }),
        };
        self.controller.order(PREPARE, &input)
    }

    fn range_around_clip(&mut self) {
        let document = self.controller.document();
        let selected = self.state.selection().clips();
        let clips = if selected.is_empty() {
            self.shown_clips().take(1).map(|clip| clip.id()).collect()
        } else {
            selected.to_vec()
        };
        let covered = clips
            .into_iter()
            .filter_map(|clip| document.clip(clip))
            .map(|clip| clip.timeline())
            .reduce(|left, right| {
                TimeRange::assume(left.start().min(right.start()), left.end().max(right.end()))
            });
        match covered {
            Some(range) => {
                self.state.select_range(range);
            }
            None => self.state.notify(NO_CLIP_FOR_RANGE),
        }
    }

    /// Вырезает отрезок со всех дорожек, кроме `spared`. Отвечает, получилось ли.
    pub(super) fn remove_range(
        &mut self,
        range: TimeRange,
        gap: GapPolicy,
        spared: Vec<TrackId>,
    ) -> bool {
        let removed = self.changed_by(EditorCommand::RemoveRanges {
            ranges: vec![range],
            gap,
            spared,
        });
        if removed.is_none() {
            return false;
        }
        self.state.timeline.range.clear();
        self.apply_transport_action(TransportAction::Seek(range.start()));
        true
    }
}
