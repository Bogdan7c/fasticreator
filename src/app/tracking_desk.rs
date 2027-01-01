//! Слежение за предметами: что на кадре обводят и поправляют рукой. Ищут и чинят службы, а ждут их в [`search_desk`](super::search_desk).
use super::EditorApp;
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ObjectId,
        project::{Clip, TrackFor, TrackingEdit},
        tracking::Trust,
    },
    ui::inspector::{LivePreview, TrackRequest},
};
use egui::{Key, Modifiers};

const OUT_OF_SIGHT: &str = "Move the playhead over the clip to pick an object.";
impl EditorApp {
    pub(super) fn follow_track_request(&mut self, request: TrackRequest) {
        match request {
            TrackRequest::Draw(subject) => self.start_box(subject),
            TrackRequest::Open(object) => self.state.choose_tracked(object),
            TrackRequest::Fix(object) => self.fix_box_of(object),
            TrackRequest::Fit(object) => {
                self.fit_surface_of(object);
            }
            TrackRequest::Lay(clip, laying) => self.lay_on_surface(clip, laying),
            TrackRequest::NextTrouble(object) => self.go_to_next_trouble(object),
            TrackRequest::Repair(way) => self.repair_track(way),
            TrackRequest::TrackAgain(object) => self.track_path_again(object),
            TrackRequest::Close => self.state.leave_tracked(),
            TrackRequest::Cancel(number) => self.stop_search(number),
            TrackRequest::SearchAnyway(number) => self.search_anyway(number),
            TrackRequest::FetchNetwork => self.tracking_network.fetch(&self.controller),
            TrackRequest::StopFetching => self.tracking_network.stop_fetching(&self.controller),
        }
    }

    /// Углы сами встают на поверхность под предметом. Те, что уже ставили, остаются на месте.
    fn fit_surface_of(&mut self, object: ObjectId) {
        self.clear_frame_for_tracking();
        self.tracking_network.ask_to_look();
        self.state.fit_tracked(object);
        let document = self.controller.document();
        let known = document.tracked_objects().get(object);
        let Some(known) = known.filter(|known| known.surface().is_empty()) else {
            return;
        };
        let at = self.shown_moment();
        let selected = document.sole_subject(self.state.selection().clips());
        let host = selected.and_then(|clip| document.host_near(clip.id(), object, at));
        let shown = host.and_then(|host| {
            let shown = document.object_on_clip(
                host.id(),
                known.path(),
                known.outline(),
                self.controller.knowledge(),
            )?;
            // Спрятанный предмет стоит по догадке: под ним может быть что угодно.
            (shown.trust_at(at)? != Trust::Hidden).then(|| shown.pose_at(at).place)
        });
        if let Some(middle) = shown {
            self.state.track_tool.surfaces.pick(middle);
        }
    }

    fn start_box(&mut self, subject: TrackFor) {
        // Обводят то, что видно: и сам клип, и видео под ним должны быть на экране.
        if let Some(reason) = self.out_of_sight(subject.clip(), OUT_OF_SIGHT) {
            self.state.notify(reason);
            return;
        }
        self.clear_frame_for_tracking();
        self.tracking_network.ask_to_look();
        self.state.track_tool.draw(subject);
    }

    /// На кадре работает что-то одно.
    pub(super) fn clear_frame_for_tracking(&mut self) {
        self.state.mask_tool.close();
        self.state.pin_tool.close();
        self.state.color_hand.put_away();
        self.finish_open_crop();
    }

    /// Пока предмет обводят или поправляют его рамку, картинка видна целиком: маска прячет всё
    /// вокруг, а потерянный предмет вместе с ней пропал бы совсем. То, что кладут на поверхность,
    /// прячется, пока не легло.
    pub(super) fn picture_for_tracking(&self) -> Option<LivePreview> {
        let document = self.controller.document();
        let tool = &self.state.track_tool;
        let boxed = tool.subject().into_iter().flat_map(|subject| {
            // Под титром обводят то, что зритель и так увидит: чужие маски не трогаем.
            let mut clips = document.clips_to_track(subject);
            clips.retain(|clip| clip.id() == subject.clip());
            clips
        });
        let hidden = tool.covering_clip();
        let fixed = tool.fixed_object().or(tool.fitted_object());
        let source =
            fixed.and_then(|object| Some(document.tracked_objects().get(object)?.source()));
        let clips = document.tracks().iter().flat_map(|track| track.clips());
        let fixed = clips.filter(|clip| source.is_some() && clip.media_source() == source);
        let masked = boxed
            .chain(fixed)
            .filter(|clip| !clip.masks().masks().is_empty());
        let unmasked: Vec<_> = masked.map(Clip::id).collect();
        let is_needed = !unmasked.is_empty() || hidden.is_some();
        is_needed.then_some(LivePreview::ForTracking { unmasked, hidden })
    }

    /// Escape убирает рамку, которую ещё не дорисовали или поправляют, и углы поверхности.
    pub(super) fn follow_track_keys(&mut self, ui: &egui::Ui) {
        let escape = || ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let tool = &self.state.track_tool;
        let is_held = tool.held_surface().is_some();
        let is_busy =
            tool.is_drawing() || tool.fixed_object().is_some() || tool.fitted_object().is_some();
        if is_busy && escape() {
            self.state.track_tool.close();
            self.state.track_tool.stop_fixing();
            self.state.track_tool.stop_fitting();
            if is_held {
                // Угол ещё в руке: он возвращается туда, откуда его взяли.
                self.apply_actions(vec![EditorAction::CancelGesture]);
            }
        }
    }

    pub(super) fn edit_tracking(&mut self, edit: TrackingEdit) {
        let edit = EditorCommand::EditTracking(edit);
        self.apply_actions(vec![EditorAction::Command(edit)]);
    }

    /// Открытый предмет удалили или отменили: показывать на кадре нечего.
    pub(super) fn resync_object(&mut self) {
        let objects = self.controller.document().tracked_objects();
        let is_known = |object: ObjectId| objects.get(object).is_some();
        if !self.state.track_tool.open_object().is_none_or(is_known) {
            self.state.track_tool.close_object();
        }
    }
}

#[cfg(test)]
#[path = "tracking_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "surface_tests.rs"]
mod surface_tests;
