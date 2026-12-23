//! Починка пути отслеженного предмета: рамку ставят на место, а плохой кусок ищут заново,
//! проводят ровно или считают закрытым.
use super::{
    EditorApp,
    tracking_desk::{NO_FILE, Purpose, order_in},
};
use crate::{
    model::{
        ids::{ClipId, ObjectId},
        project::{TrackRepair, TrackingEdit},
        time::Time,
        tracking::MotionPath,
    },
    ui::inspector::RepairWay,
};

const NOT_HERE: &str = "Move the playhead to the part of the clip you want to fix.";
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
        self.state.track_tool.fix(object);
    }

    pub(super) fn repair_track(&mut self, way: RepairWay) {
        let Some(spot) = self.spot_to_repair() else {
            self.state.notify(NOT_HERE);
            return;
        };
        if self.state.track_tool.is_repairing(spot.object) {
            // Прежняя починка ещё ищет: две сразу затёрли бы друг друга.
            return;
        }
        match way {
            RepairWay::Track => self.track_again(&spot),
            RepairWay::Glide => self.rewrite_stretch(&spot, MotionPath::glided),
            RepairWay::Hide => self.rewrite_stretch(&spot, MotionPath::hidden_in),
        }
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

    fn track_again(&mut self, spot: &Spot) {
        let document = self.controller.document();
        let moved = self.state.track_tool.moved_box(spot.at);
        let Some(repair) = document.track_repair(spot.host, spot.object, spot.at, moved) else {
            self.state.notify(NOT_HERE);
            return;
        };
        let known = document.tracked_objects().get(spot.object);
        let name = known.map_or_else(String::new, |object| object.name().to_owned());
        let recognition = self
            .tracking_network
            .recognition(&self.workspace.settings().tracking);
        let Some(order) = order_in(document, &repair.place, recognition) else {
            self.state.notify(NO_FILE);
            return;
        };
        let asked_by = spot.asked_by;
        let purpose = Purpose::Repair {
            repair,
            name,
            asked_by,
        };
        self.tracking.start(order, purpose);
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
        self.edit_tracking(TrackingEdit::Mend { object, path });
        self.state.track_tool.forget_moved_box();
    }

    /// Починка нашла свой кусок. Предмета за это время могло не стать: тогда чинить нечего.
    pub(super) fn finish_repair(&mut self, repair: &TrackRepair, found: &MotionPath) {
        let document = self.controller.document();
        if let Some(path) = document.repaired_path(repair, found) {
            let object = repair.object;
            self.edit_tracking(TrackingEdit::Mend { object, path });
            self.state.track_tool.forget_moved_box();
        }
    }
}
