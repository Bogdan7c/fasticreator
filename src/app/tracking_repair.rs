//! Починка пути отслеженного предмета: рамку ставят на место, а плохой кусок ищут заново,
//! проводят ровно или считают закрытым.
use super::{EditorApp, search_desk::AskedAt};
use crate::{
    model::{
        ids::{ClipId, ObjectId},
        project::{Clip, TrackingEdit},
        time::Time,
        tracking::MotionPath,
    },
    state::player::TransportAction,
    ui::inspector::RepairWay,
};

const NOT_HERE: &str = "Move the playhead to the part of the clip you want to fix.";
const ALL_GOOD: &str = "The object is tracked well all the way.";
const BUSY: &str = "This object is already being fixed. Wait for that to finish or stop it first.";
const NO_SUPPORT: &str = "There is no tracked part around to glide between.";

/// Что и где чинят.
struct Spot {
    asked_by: ClipId,
    host: ClipId,
    object: ObjectId,
    at: Time,
}

impl EditorApp {
    pub(super) fn fix_box_of(&mut self, object: ObjectId) {
        self.clear_frame_for_tracking();
        self.state.fix_tracked(object);
    }

    pub(super) fn repair_track(&mut self, way: RepairWay) {
        let Some(spot) = self.spot_to_repair() else {
            self.state.notify(NOT_HERE);
            return;
        };
        if self.state.track_tool.is_repairing(spot.object) {
            // Прежняя починка ещё ищет: две сразу затёрли бы друг друга.
            self.state.notify(BUSY);
            return;
        }
        match way {
            RepairWay::Track => self.track_again(&spot),
            RepairWay::Glide => self.rewrite_stretch(&spot, MotionPath::glided),
            RepairWay::Hide => self.rewrite_stretch(&spot, MotionPath::hidden_in),
        }
    }

    /// Ищет весь путь заново: видео под ним подменили. Всё, что за предметом едет, до конца поиска остаётся на прежнем пути.
    pub(super) fn track_path_again(&mut self, object: ObjectId) {
        if self.state.track_tool.is_repairing(object) {
            self.state.notify(BUSY);
            return;
        }
        let document = self.controller.document();
        let Some(known) = document.tracked_objects().get(object).cloned() else {
            return;
        };
        // Ход показывают на клипе с этим видео: сперва на том, где предмет показали, потом на том, который виден, потом на любом.
        let has_it = |clip: &&Clip| clip.media_source() == Some(known.source());
        let own = known.shown_on().and_then(|clip| document.clip(clip));
        let mut shown = document.tracks().iter().flat_map(|track| track.clips());
        let host = own.filter(has_it).or_else(|| shown.find(has_it));
        let host = host.or_else(|| document.clips_everywhere().find(has_it));
        let Some(host) = host.map(Clip::id) else {
            self.state.notify(NOT_HERE);
            return;
        };
        let selected = document.sole_subject(self.state.selection().clips());
        let asked = AskedAt {
            asked_by: selected.map_or(host, Clip::id),
            host,
        };
        self.track_whole(&known, asked);
    }

    fn spot_to_repair(&self) -> Option<Spot> {
        let document = self.controller.document();
        let object = self.state.track_tool.open_object()?;
        let selected = document.sole_subject(self.state.selection().clips())?;
        let at = document.shown_time(self.state.player.playhead());
        let host = document.host_near(selected.id(), object, at)?;
        Some(Spot {
            asked_by: selected.id(),
            host: host.id(),
            object,
            at,
        })
    }

    /// Ставит плеер на следующее плохое место и открывает его починку. После последнего идёт
    /// первое.
    pub(super) fn go_to_next_trouble(&mut self, object: ObjectId) {
        let document = self.controller.document();
        let Some(selected) = document.sole_subject(self.state.selection().clips()) else {
            return;
        };
        let troubles = document.troubles_near(selected.id(), object);
        let playhead = self.shown_moment();
        let next = troubles.iter().find(|at| **at > playhead);
        let Some(next) = next.or(troubles.first()).copied() else {
            self.state.notify(ALL_GOOD);
            return;
        };
        self.apply_transport_action(TransportAction::Seek(next));
        self.fix_box_of(object);
    }

    fn track_again(&mut self, spot: &Spot) {
        let document = self.controller.document();
        let moved = self.state.track_tool.moved_box(spot.at);
        let found = document.spot_to_repair(
            spot.host,
            spot.object,
            spot.at,
            moved,
            self.controller.knowledge(),
        );
        let asked = AskedAt {
            asked_by: spot.asked_by,
            host: spot.host,
        };
        let variant = self.controller.variant();
        if !found.is_some_and(|found| self.mend(variant, found, asked)) {
            self.state.notify(NOT_HERE);
        }
    }

    /// Меняет кусок пути без поиска.
    fn rewrite_stretch(
        &mut self,
        spot: &Spot,
        rewrite: impl FnOnce(&MotionPath, crate::model::time::TimeSpan) -> Option<MotionPath>,
    ) {
        let document = self.controller.document();
        let stretch = document.stretch_to_repair(spot.host, spot.object, spot.at);
        let known = document.tracked_objects().get(spot.object);
        let Some((stretch, known)) = stretch.zip(known) else {
            self.state.notify(NOT_HERE);
            return;
        };
        let Some(path) = rewrite(known.path(), stretch.span) else {
            self.state.notify(NO_SUPPORT);
            return;
        };
        let object = spot.object;
        // Человек решил сам, как быть с этим местом: больше оно не плохое.
        let host = document.clip(spot.host);
        let checked = host.map(|host| path.frame_from(host.frame_moment_at(spot.at)));
        self.edit_tracking(TrackingEdit::Mend {
            object,
            path,
            checked,
        });
        self.state.track_tool.forget_moved_box();
    }
}
