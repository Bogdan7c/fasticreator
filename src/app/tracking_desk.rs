//! Слежение за предметами: что на кадре обводят и поправляют рукой и починка пути. Новые предметы ищет [`search_desk`](super::search_desk).
//!
//! До конца поиска документ ничего не знает: отмена и автосохранение не видят половины пути.
use super::EditorApp;
use crate::{
    editor::{EditorAction, EditorCommand},
    engine::object_tracking::{ObjectTracking, order_for, path_of},
    model::{
        ids::{ClipId, ObjectId},
        project::{Clip, Project, TrackFor, TrackPlace, TrackRepair, TrackingEdit},
        tracking::Trust,
    },
    state::track_tool::Search,
    ui::{
        inspector::{LivePreview, TrackRequest},
        notices,
    },
};
use egui::{Key, Modifiers};
use media_engine::{
    error::EngineError,
    tracking::{Recognition, TrackOrder, TrackingProgress},
};
use protocol::VariantId;

const OUT_OF_SIGHT: &str = "Move the playhead over the clip to pick an object.";
/// Заказ, который ещё ищут.
struct Job {
    number: u64,
    repairing: Repairing,
}

/// Починка пути предмета, который уже есть.
pub(super) struct Repairing {
    pub(super) repair: TrackRepair,
    /// В какой ветке её попросили: путь у предмета в каждой свой.
    pub(super) variant: VariantId,
    pub(super) name: String,
    /// Клип, с которым её попросили.
    pub(super) asked_by: ClipId,
}

impl Job {
    /// Как починку видят панели.
    fn shown(&self, progress: &TrackingProgress, document: &Project) -> Search {
        let Repairing {
            repair,
            name,
            asked_by,
            ..
        } = &self.repairing;
        let found = path_of(progress, &repair.place.outline);
        let known = document.tracked_objects().get(repair.object);
        // Пока новых кадров нет, видно прежний путь.
        let path = found
            .and_then(|found| document.repaired_path(repair, &found))
            .or_else(|| known.map(|object| object.path().clone()));
        Search {
            number: self.number,
            subject: TrackFor::Clip(*asked_by),
            clip: repair.place.clip,
            name: name.clone(),
            outline: known.map_or(repair.place.outline, |object| *object.outline()),
            share: progress.share,
            path,
            repairs: Some(repair.object),
            is_laying: false,
        }
    }
}

pub(super) struct TrackingDesk {
    tracker: Box<dyn ObjectTracking>,
    jobs: Vec<Job>,
    /// Когда окно в последний раз спрашивало, как идёт поиск.
    asked_at: Option<f64>,
}

impl TrackingDesk {
    pub(super) fn new(tracker: Box<dyn ObjectTracking>) -> Self {
        Self {
            tracker,
            jobs: Vec::new(),
            asked_at: None,
        }
    }

    /// Другой проект: прежние поиски ему не нужны.
    pub(super) fn forget_project(&mut self) {
        for job in self.jobs.drain(..) {
            self.tracker.forget(job.number);
        }
    }

    fn forget(&mut self, number: u64) -> Option<Job> {
        self.tracker.forget(number);
        let index = self.jobs.iter().position(|job| job.number == number)?;
        Some(self.jobs.remove(index))
    }

    /// Заказывает починку.
    pub(super) fn start(&mut self, number: u64, order: TrackOrder, repairing: Repairing) {
        self.tracker.order(number, order);
        self.jobs.push(Job { number, repairing });
        // О новом поиске полоска под клипом говорит сразу.
        self.asked_at = None;
    }
}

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
            TrackRequest::Close => self.state.leave_tracked(),
            TrackRequest::Cancel(number) if self.stop_search(number) => {}
            TrackRequest::Cancel(number) => {
                self.tracking.forget(number);
                let searches = &mut self.state.track_tool.searches;
                searches.retain(|search| search.number != number);
            }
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

    /// Раз в кадр: обновляет ход починок и забирает готовое.
    pub(super) fn follow_tracking(&mut self, context: &egui::Context) {
        self.forget_repairs_of_gone_variants();
        if self.tracking.jobs.is_empty() {
            return;
        }
        let interval = self.config.background.tracking_interval;
        context.request_repaint_after(interval);
        let now = context.input(|input| input.time);
        let is_early = self.tracking.asked_at.is_some_and(|asked| {
            // Часы окна могли начаться заново.
            now >= asked && now - asked < interval.as_secs_f64()
        });
        if is_early {
            return;
        }
        self.tracking.asked_at = Some(now);
        let mut ready = Vec::new();
        let mut searches = Vec::new();
        for job in &self.tracking.jobs {
            let Some(progress) = self.tracking.tracker.progress(job.number) else {
                continue;
            };
            searches.push(job.shown(&progress, self.controller.document()));
            if progress.outcome.is_some() {
                ready.push((job.number, progress));
            }
        }
        let shown = &mut self.state.track_tool.searches;
        shown.retain(|search| search.repairs.is_none());
        shown.extend(searches);
        for (number, progress) in ready {
            self.finish_tracking(number, &progress);
        }
    }

    /// Ветку убрали: починенному лечь некуда.
    fn forget_repairs_of_gone_variants(&mut self) {
        let is_gone = |job: &&Job| !self.controller.has_variant(job.repairing.variant);
        let gone = self.tracking.jobs.iter().filter(is_gone);
        let gone: Vec<u64> = gone.map(|job| job.number).collect();
        for number in gone {
            self.tracking.forget(number);
            let searches = &mut self.state.track_tool.searches;
            searches.retain(|search| search.number != number);
        }
    }

    /// Починка закончена. Новый кусок входит в документ одной правкой.
    fn finish_tracking(&mut self, number: u64, progress: &TrackingProgress) {
        let variant = self.controller.variant();
        // Путь у предмета один на все монтажи ветки.
        let is_here = |job: &&Job| job.number == number && job.repairing.variant == variant;
        // Пока рука ведёт другую правку или открыта другая ветка, готовое подождёт.
        if self.controller.gesture_active() || !self.tracking.jobs.iter().any(|job| is_here(&job)) {
            return;
        }
        let Some(job) = self.tracking.forget(number) else {
            return;
        };
        let searches = &mut self.state.track_tool.searches;
        searches.retain(|search| search.number != number);
        if let Some(Err(error)) = &progress.outcome {
            self.state.notify(notices::engine_error_text(error));
            return;
        }
        let repair = &job.repairing.repair;
        match path_of(progress, &repair.place.outline) {
            Some(path) => self.finish_repair(repair, &path),
            None => {
                let nothing = EngineError::NothingToTrack;
                self.state.notify(notices::engine_error_text(&nothing));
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

/// Заказ движку. `None` — файла нет.
pub(super) fn order_in(
    document: &Project,
    place: &TrackPlace,
    recognition: Option<Recognition>,
) -> Option<TrackOrder> {
    let source = document.media_source(place.source)?;
    let file = source.asset_path()?.into();
    let profile = source.color().profile();
    Some(order_for(&place.into(), file, profile, recognition))
}

#[cfg(test)]
#[path = "tracking_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "surface_tests.rs"]
mod surface_tests;
