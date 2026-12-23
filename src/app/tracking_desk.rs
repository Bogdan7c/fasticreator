//! Слежение за предметами: заказ, ход поиска и предмет в документе, когда поиск закончен.
//!
//! До конца поиска документ ничего не знает: отмена и автосохранение не видят половины пути.
use super::EditorApp;
use crate::{
    editor::{EditorAction, EditorCommand},
    engine::object_tracking::{ObjectTracking, order_for, path_of},
    model::{
        ids::ObjectId,
        project::{DrawnBox, Follower, Project, SequenceId, TrackFor, TrackPlace, TrackingEdit},
        time::Time,
        tracking::ObjectSpec,
    },
    state::track_tool::Search,
    ui::{inspector::TrackRequest, notices},
};
use egui::{Key, Modifiers};
use media_engine::tracking::TrackingProgress;

const OUT_OF_SIGHT: &str = "Move the playhead over the clip to pick an object.";
const NO_PICTURE: &str = "There is no video under the box. Draw it on the picture.";
const NO_FILE: &str = "The file of this clip is missing.";
const FOLLOWER_LEFT: &str = "The object is tracked, but there is nothing to attach to it anymore.";

/// Заказ, который ещё ищут.
struct Job {
    number: u64,
    subject: TrackFor,
    /// Монтаж, где обвели предмет: привязка возможна только в нём.
    sequence: SequenceId,
    /// Момент монтажа, в который обвели предмет.
    at: Time,
    place: TrackPlace,
    name: String,
}

pub(super) struct TrackingDesk {
    tracker: Box<dyn ObjectTracking>,
    jobs: Vec<Job>,
    last_number: u64,
    /// Когда окно в последний раз спрашивало, как идёт поиск.
    asked_at: Option<f64>,
}

impl TrackingDesk {
    pub(super) fn new(tracker: Box<dyn ObjectTracking>) -> Self {
        Self {
            tracker,
            jobs: Vec::new(),
            last_number: 0,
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
}

impl EditorApp {
    pub(super) fn follow_track_request(&mut self, request: TrackRequest) {
        match request {
            TrackRequest::Draw(subject) => self.start_box(subject),
            TrackRequest::Open(object) => self.state.track_tool.open(object),
            TrackRequest::Close => self.state.track_tool.close_object(),
            TrackRequest::Cancel(number) => {
                self.tracking.forget(number);
                let searches = &mut self.state.track_tool.searches;
                searches.retain(|search| search.number != number);
            }
        }
    }

    fn start_box(&mut self, subject: TrackFor) {
        // Обводят то, что видно: и сам клип, и видео под ним должны быть на экране.
        if let Some(reason) = self.out_of_sight(subject.clip(), OUT_OF_SIGHT) {
            self.state.notify(reason);
            return;
        }
        // На кадре работает что-то одно.
        self.state.mask_tool.close();
        self.state.color_hand.put_away();
        self.finish_open_crop();
        self.state.track_tool.draw(subject);
    }

    /// Escape убирает рамку, которую ещё не дорисовали.
    pub(super) fn follow_track_keys(&mut self, ui: &egui::Ui) {
        let escape = || ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        if self.state.track_tool.is_drawing() && escape() {
            self.state.track_tool.close();
        }
    }

    /// Раз в кадр: заказывает обведённое, обновляет ход поисков и забирает готовое.
    pub(super) fn follow_tracking(&mut self, context: &egui::Context) {
        if let Some((subject, drawn)) = self.state.track_tool.take_drawn() {
            self.order_tracking(subject, drawn);
        }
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
            let path = path_of(&progress);
            if progress.outcome.is_some() {
                ready.push((job.number, progress.clone()));
            }
            searches.push(Search {
                number: job.number,
                subject: job.subject,
                clip: job.place.clip,
                name: job.name.clone(),
                outline: job.place.outline,
                share: progress.share,
                path,
            });
        }
        self.state.track_tool.searches = searches;
        for (number, progress) in ready {
            self.finish_tracking(number, &progress);
        }
    }

    fn order_tracking(&mut self, subject: TrackFor, drawn: DrawnBox) {
        let document = self.controller.document();
        let at = document.shown_time(self.state.player.playhead());
        let Some(place) = document.track_place(subject, at, drawn) else {
            self.state.notify(NO_PICTURE);
            return;
        };
        let source = document.media_source(place.source);
        let Some((file, color)) =
            source.and_then(|source| Some((source.asset_path()?, source.color())))
        else {
            self.state.notify(NO_FILE);
            return;
        };
        let order = order_for(&place, file.into(), color.profile());
        let name = self.free_name(document);
        let sequence = document.open_sequence();
        self.tracking.last_number += 1;
        let number = self.tracking.last_number;
        self.tracking.tracker.order(number, order);
        self.tracking.jobs.push(Job {
            number,
            subject,
            sequence,
            at,
            place,
            name,
        });
        // О новом поиске полоска под клипом говорит сразу.
        self.tracking.asked_at = None;
    }

    /// «Object 3»: первое имя, которого нет ни у предметов, ни у идущих поисков.
    fn free_name(&self, document: &Project) -> String {
        let is_taken = |name: &str| {
            let mut objects = document.tracked_objects().iter();
            let mut jobs = self.tracking.jobs.iter();
            objects.any(|object| object.name() == name) || jobs.any(|job| job.name == name)
        };
        let mut names = (1..).map(|number: u32| format!("Object {number}"));
        // Чисел больше, чем предметов: свободное найдётся.
        names.find(|name| !is_taken(name)).unwrap_or_default()
    }

    /// Поиск закончен. Предмет и привязка входят в документ одной правкой.
    fn finish_tracking(&mut self, number: u64, progress: &TrackingProgress) {
        let open = self.controller.document().open_sequence();
        let is_here = |job: &&Job| job.number == number && job.sequence == open;
        // Пока рука ведёт другую правку или открыт другой монтаж, готовое подождёт.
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
        let Some(path) = path_of(progress) else {
            self.state
                .notify(notices::engine_error_text(&NOTHING_FOUND));
            return;
        };
        let document = self.controller.document();
        if document.media_source(job.place.source).is_none() {
            // Файл убрали из проекта, пока его смотрели: предмету взяться неоткуда.
            return;
        }
        let wanted = job.subject.follower();
        let attach = wanted.filter(|follower| exists(document, *follower));
        let is_lost = wanted.is_some() && attach.is_none();
        let object = Box::new(ObjectSpec {
            name: job.name,
            source: job.place.source,
            drawn_at: job.place.drawn_at,
            outline: job.place.outline,
            path,
        });
        let at = job.at;
        let edit = TrackingEdit::Add { object, attach, at };
        self.apply_actions(vec![EditorAction::Command(EditorCommand::EditTracking(
            edit,
        ))]);
        if is_lost {
            self.state.notify(FOLLOWER_LEFT);
        }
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

const NOTHING_FOUND: media_engine::error::EngineError =
    media_engine::error::EngineError::NothingToTrack;

fn exists(document: &Project, follower: Follower) -> bool {
    let clip = document.clip(follower.clip());
    match follower {
        Follower::Clip(_) => clip.is_some(),
        Follower::Mask { mask, .. } => clip.is_some_and(|clip| clip.mask(mask).is_some()),
    }
}

#[cfg(test)]
#[path = "tracking_tests.rs"]
mod tests;
