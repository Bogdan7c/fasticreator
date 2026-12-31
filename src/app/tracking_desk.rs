//! Слежение за предметами: заказ, ход поиска и предмет в документе, когда поиск закончен.
//!
//! До конца поиска документ ничего не знает: отмена и автосохранение не видят половины пути.
use super::EditorApp;
use crate::{
    editor::{DocumentRevision, EditorAction, EditorCommand},
    engine::object_tracking::{ObjectTracking, order_for, path_of},
    model::{
        ids::{ClipId, ObjectId},
        project::{
            Clip, DrawnBox, Follower, Project, TrackFor, TrackPlace, TrackRepair, TrackingEdit,
        },
        time::Time,
        tracking::{Corners, MotionPath, ObjectSpec, SurfaceFit, Trust, WhenHidden},
    },
    state::{client_view::Seat, last_choice::ChoiceTurn, track_tool::Search},
    ui::{
        inspector::{LivePreview, TrackRequest},
        notices,
    },
};
use egui::{Key, Modifiers};
use media_engine::tracking::{Recognition, TrackOrder, TrackingProgress};
use protocol::VariantId;

/// Как зовут предмет, пока его не переименовали.
pub(super) const OBJECT: &str = "Object";
const OUT_OF_SIGHT: &str = "Move the playhead over the clip to pick an object.";
const NO_PICTURE: &str = "There is no video under the box. Draw it on the picture.";
pub(super) const NO_FILE: &str = "The file of this clip is missing.";
const FOLLOWER_LEFT: &str = "The object is tracked, but there is nothing to attach to it anymore.";

/// Заказ, который ещё ищут.
struct Job {
    number: u64,
    purpose: Purpose,
}

pub(super) enum Purpose {
    New(NewObject),
    /// Починка пути предмета, который уже есть.
    Repair {
        repair: TrackRepair,
        /// В какой ветке её попросили: путь у предмета в каждой свой.
        variant: VariantId,
        name: String,
        /// Клип, с которым её попросили.
        asked_by: ClipId,
    },
}

pub(super) struct NewObject {
    pub(super) subject: TrackFor,
    /// Откуда смотрели, когда обвели предмет: привязка возможна только в этой ветке и этом монтаже, а место на кадре — в этом
    /// виде и формате.
    pub(super) seen_from: Seat,
    /// Момент монтажа, в который обвели предмет.
    pub(super) at: Time,
    pub(super) place: TrackPlace,
    pub(super) name: String,
    /// Углы поверхности на картинке файла, если предмет выбрали щелчком по ней.
    pub(super) surface: Option<Corners>,
    /// Ревизия броска на картинку, частью которого станет найденное: отменятся они вместе. `None` — предмет ищут сам по
    /// себе.
    pub(super) completes: Option<DocumentRevision>,
    /// Что делать привязанному, пока предмета не видно.
    pub(super) when_hidden: WhenHidden,
    /// На каком ходу выбора обвели.
    pub(super) asked: ChoiceTurn,
}

impl Job {
    fn name(&self) -> &str {
        match &self.purpose {
            Purpose::New(object) => &object.name,
            Purpose::Repair { name, .. } => name,
        }
    }

    /// В какой ветке ляжет найденное.
    const fn variant(&self) -> VariantId {
        match &self.purpose {
            Purpose::New(object) => object.seen_from.variant,
            Purpose::Repair { variant, .. } => *variant,
        }
    }

    /// Где и какую рамку ищут.
    const fn place(&self) -> &TrackPlace {
        match &self.purpose {
            Purpose::New(object) => &object.place,
            Purpose::Repair { repair, .. } => &repair.place,
        }
    }

    /// Как поиск видят панели.
    fn shown(&self, progress: &TrackingProgress, document: &Project) -> Search {
        let found = path_of(progress, &self.place().outline);
        let (subject, place, path, outline, repairs) = match &self.purpose {
            Purpose::New(object) => {
                let outline = object.place.outline;
                (object.subject, &object.place, found, outline, None)
            }
            Purpose::Repair {
                repair, asked_by, ..
            } => {
                let known = document.tracked_objects().get(repair.object);
                // Пока новых кадров нет, видно прежний путь.
                let path = found
                    .and_then(|found| document.repaired_path(repair, &found))
                    .or_else(|| known.map(|object| object.path().clone()));
                let outline = known.map_or(repair.place.outline, |object| *object.outline());
                let subject = TrackFor::Clip(*asked_by);
                (subject, &repair.place, path, outline, Some(repair.object))
            }
        };
        Search {
            number: self.number,
            subject,
            clip: place.clip,
            name: self.name().to_owned(),
            outline,
            share: progress.share,
            path,
            repairs,
            is_laying: matches!(&self.purpose, Purpose::New(object) if object.surface.is_some()),
        }
    }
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

    /// Заказывает поиск.
    pub(super) fn start(&mut self, order: TrackOrder, purpose: Purpose) {
        self.last_number += 1;
        let number = self.last_number;
        self.tracker.order(number, order);
        self.jobs.push(Job { number, purpose });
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

    /// Раз в кадр: заказывает обведённое, обновляет ход поисков и забирает готовое.
    pub(super) fn follow_tracking(&mut self, context: &egui::Context) {
        if let Some((subject, drawn)) = self.state.track_tool.take_drawn() {
            self.order_tracking(subject, drawn);
        }
        self.forget_undone_drops();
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
        self.state.track_tool.searches = searches;
        for (number, progress) in ready {
            self.finish_tracking(number, &progress);
        }
    }

    /// Брошенное отменили или убрали: искать для него больше нечего.
    fn forget_undone_drops(&mut self) {
        // Состав монтажа у всех видов и форматов один.
        let document = self.controller.document();
        let seat = self.controller.seat();
        let is_undone = |job: &&Job| {
            if !self.controller.has_variant(job.variant()) {
                // Ветку убрали: найденному лечь некуда.
                return true;
            }
            match &job.purpose {
                Purpose::New(object) => {
                    let mut follower = object.subject.follower().into_iter();
                    object.completes.is_some()
                        && seat.sees_montage_of(object.seen_from)
                        && follower.any(|follower| !exists(document, follower))
                }
                Purpose::Repair { .. } => false,
            }
        };
        let undone = self.tracking.jobs.iter().filter(is_undone);
        let undone: Vec<u64> = undone.map(|job| job.number).collect();
        for number in undone {
            self.tracking.forget(number);
            let searches = &mut self.state.track_tool.searches;
            searches.retain(|search| search.number != number);
        }
    }

    fn order_tracking(&mut self, subject: TrackFor, drawn: DrawnBox) {
        let document = self.controller.document();
        let at = document.shown_time(self.state.player.playhead());
        let Some(place) = document.track_place(subject, at, drawn, self.controller.knowledge())
        else {
            self.state.notify(NO_PICTURE);
            return;
        };
        let recognition = self
            .tracking_network
            .recognition(&self.workspace.settings().tracking);
        let Some(order) = order_in(document, &place, recognition) else {
            self.state.notify(NO_FILE);
            return;
        };
        let name = self.free_name(document, OBJECT);
        let object = NewObject {
            subject,
            seen_from: self.controller.seat(),
            at,
            place,
            name,
            surface: None,
            completes: None,
            when_hidden: WhenHidden::default(),
            asked: self.turn_of_request(),
        };
        self.tracking.start(order, Purpose::New(object));
    }

    /// «Object 3»: первое имя, которого нет ни у предметов, ни у идущих поисков.
    pub(super) fn free_name(&self, document: &Project, kind: &str) -> String {
        let is_taken = |name: &str| {
            let mut objects = document.tracked_objects().iter();
            let mut jobs = self.tracking.jobs.iter();
            objects.any(|object| object.name() == name) || jobs.any(|job| job.name() == name)
        };
        let mut names = (1..).map(|number: u32| format!("{kind} {number}"));
        // Чисел больше, чем предметов: свободное найдётся.
        names.find(|name| !is_taken(name)).unwrap_or_default()
    }

    /// Поиск закончен. Найденное входит в документ одной правкой.
    fn finish_tracking(&mut self, number: u64, progress: &TrackingProgress) {
        let seat = self.controller.seat();
        let is_here = |job: &&Job| {
            let fits = match &job.purpose {
                Purpose::New(object) => seat.sees_montage_of(object.seen_from),
                // Путь у предмета один на все монтажи ветки.
                Purpose::Repair { variant, .. } => *variant == seat.variant,
            };
            job.number == number && fits
        };
        // Пока рука ведёт другую правку или открыт другой монтаж или другая ветка, готовое подождёт.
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
        let Some(path) = path_of(progress, &job.place().outline) else {
            self.state
                .notify(notices::engine_error_text(&NOTHING_FOUND));
            return;
        };
        match job.purpose {
            Purpose::New(object) => self.add_object(object, path),
            Purpose::Repair { repair, .. } => self.finish_repair(&repair, &path),
        }
    }

    fn add_object(&mut self, job: NewObject, path: MotionPath) {
        // Формат, в котором обводили, могли убрать: предмет от этого не пропал, а место на кадре берут из ближайшего. Оно
        // есть всегда, поэтому отказать в чтении нечему.
        let Ok(document) = self.controller.read_near(job.seen_from) else {
            return;
        };
        let seen_from = job.seen_from.at(document.place());
        if document.media_source(job.place.source).is_none() {
            // Файл убрали из проекта, пока его смотрели: предмету взяться неоткуда.
            return;
        }
        let wanted = job.subject.follower();
        let attach = wanted.filter(|follower| exists(&document, *follower));
        let is_lost = wanted.is_some() && attach.is_none();
        let object = Box::new(ObjectSpec {
            name: job.name,
            source: job.place.source,
            drawn_at: job.place.drawn_at,
            outline: job.place.outline,
            surface: job.surface.map_or_else(SurfaceFit::default, |corners| {
                SurfaceFit::placed(job.place.drawn_at, corners)
            }),
            path,
            checked: Vec::new(),
        });
        let at = job.at;
        let area = attach.and_then(|follower| self.laid_area_in(&document, follower.clip(), at));
        let edit = TrackingEdit::Add {
            object,
            attach,
            at,
            lay: area,
            when_hidden: job.when_hidden,
        };
        let command = EditorCommand::EditTracking(edit);
        self.answering(job.asked, |app| match job.completes {
            Some(since) => app.complete_command(since, seen_from, command),
            None => app.carry_out_at(seen_from, command),
        });
        if is_lost {
            self.state.notify(FOLLOWER_LEFT);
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

const NOTHING_FOUND: media_engine::error::EngineError =
    media_engine::error::EngineError::NothingToTrack;

fn exists(document: &Project, follower: Follower) -> bool {
    let clip = document.clip(follower.clip());
    match follower {
        Follower::Clip(_) | Follower::LineEnd { .. } | Follower::Frame(_) => clip.is_some(),
        Follower::Mask { mask, .. } => clip.is_some_and(|clip| clip.mask(mask).is_some()),
    }
}

#[cfg(test)]
#[path = "tracking_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "surface_tests.rs"]
mod surface_tests;
