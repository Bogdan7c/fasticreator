//! Вырезанные предметы и накидки глазами окна: как идёт каждая, что её держит и кнопка «Cut out».
//!
//! Считают их службы [`masks.cut_out`](crate::session::services::objects::masks::cut_out) и
//! [`tracking.surface.cover`](crate::session::services::objects::masks::cover), чаще всего сами. Окно только показывает то, что они помнят: ни диска, ни своего расписания здесь нет.
use super::EditorApp;
use crate::{
    engine::{cutouts::CutoutRecipe, mask_making::CutoutFrames},
    model::{ids::MaskId, project::Clip},
    session::{
        services::objects::masks::{
            FilmOf, FilmState, KnownFilms, MaskMemory,
            cut_out::{CUT_OUT, CutOutInput},
        },
        works::Ticket,
    },
    state::{object_search::CutoutView, track_tool::VeilView},
    ui::notices,
};
use kernel::ProjectTurn;
use media_engine::stacks::Lack;
use protocol::JobState;
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Готовое, из которого собирают картинку.
pub(super) struct ReadyMasks {
    pub(super) cutouts: KnownFilms,
    pub(super) covers: KnownFilms,
    pub(super) frames: CutoutFrames,
}

impl ReadyMasks {
    pub(super) fn of(memory: &MaskMemory, frames: CutoutFrames) -> Self {
        Self {
            cutouts: memory.cutouts.clone(),
            covers: memory.covers.clone(),
            frames,
        }
    }

    /// Другие числа — на диске прибавилось готового, и картинку пора собрать заново.
    pub(super) fn grown(&self) -> [u64; 2] {
        [self.cutouts.grown(), self.covers.grown()]
    }
}

/// Маска, которую велели вырезать кнопкой.
struct Awaited {
    of: FilmOf,
    work: Ticket,
    project: ProjectTurn,
    /// Чем её режут.
    recipe: CutoutRecipe,
    /// Просьба остаётся, хотя эту работу остановили: вырезать будут по-новому.
    goes_on: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct CutoutDesk {
    awaited: Vec<Awaited>,
}

impl CutoutDesk {
    fn awaits(&self, of: FilmOf) -> bool {
        self.awaited.iter().any(|own| own.of == of)
    }
}

impl EditorApp {
    /// Раз в кадр: чем вырезать, чем кончилось велённое и как идут маски и накидка выделенного клипа. О других в окне не говорится.
    pub(super) fn follow_cutouts(&mut self) {
        let models = self.engine_ports.known_models();
        let cutting = self.workspace.settings().of_works().objects.cutting;
        let recipe = cutting.recipe(models.catalogue(), |model| models.folder(model));
        self.follow_awaited_cutouts(&recipe);
        self.follow_damaged_films();
        self.playback.set_cutout_recipe(recipe);
        self.show_cutouts(cutting.starts_at_once);
        self.show_cover();
    }

    /// Stop в общей полосе. О велённой маске служба узнаёт сразу: иначе, отпустив её, она тут же взялась бы за ту же плёнку сама.
    pub(super) fn stop_order(&mut self, number: u64) {
        #[cfg(test)]
        super::reached::note("job.cancel");
        self.controller.stop_wanted(number);
        let own = self.cutouts.awaited.iter();
        let stopped = own.filter(|own| {
            let state = self.controller.work_state(&own.work);
            matches!(state, JobState::Stopping | JobState::Cancelled)
        });
        let take_back = self.taking_back();
        stopped.for_each(|own| take_back(own.project, own.of));
    }

    /// Дальше за такую сами не берутся, пока не попросят снова.
    fn taking_back(&self) -> impl Fn(ProjectTurn, FilmOf) + Send + 'static {
        let films = self.engine_ports.objects().masks().cutouts.clone();
        let followers = self.engine_ports.afresh().clone();
        move |project, of| {
            films.take_back(project, of);
            followers.ask_again();
        }
    }

    fn follow_awaited_cutouts(&mut self, recipe: &CutoutRecipe) {
        for own in std::mem::take(&mut self.cutouts.awaited) {
            if own.project != self.controller.project_turn() {
                continue;
            }
            // Выбрали другую сеть или подробность: прежняя маска уже не нужна, а просьба остаётся, и по-новому её вырежет сама служба.
            if own.recipe != *recipe {
                own.goes_on.store(true, Ordering::Release);
                self.controller.stop_work(&own.work);
                continue;
            }
            let films = &self.engine_ports.objects().masks().cutouts;
            match self.controller.work_state(&own.work) {
                JobState::Failed { refusal } => {
                    let state = films.state_of(own.project, own.of);
                    // О том, что не вышло посчитать, сказано прямо у маски.
                    if !matches!(state, Some(FilmState::Failed(_))) {
                        self.state.notify(self.controller.refusal_text(&refusal));
                    }
                }
                // Маску поправили, пока её считали: просьба остаётся в силе, и служба возьмётся за новую сама. А остановленную отпускают и без кадра: [`Self::cut_out`].
                JobState::Done { .. } | JobState::Outdated | JobState::Cancelled => {}
                _ => self.cutouts.awaited.push(own),
            }
        }
    }

    /// Чего показанный кадр от служб не дождётся: недоделанное остановили, оно не вышло, или делать его не на чем.
    pub(super) fn masks_left_undone(&self) -> BTreeSet<Lack> {
        let project = self.controller.project_turn();
        let variant = self.controller.variant();
        let masks = self.engine_ports.objects().masks();
        let known = [
            (&masks.cutouts, Lack::ObjectMask),
            (&masks.covers, Lack::Cover),
        ];
        let undone = known
            .into_iter()
            .filter(|(films, _)| films.is_left_undone(project, variant));
        undone.map(|(_, lack)| lack).collect()
    }

    /// Показ наткнулся на испорченный кадр: готовое в открытой ветке сверят, и посчитают заново то, что не читается.
    fn follow_damaged_films(&mut self) {
        let clips = self.playback.take_damaged_clips();
        if clips.is_empty() {
            return;
        }
        let project = self.controller.project_turn();
        let variant = self.controller.variant();
        let masks = self.engine_ports.objects().masks();
        let films = [&masks.cutouts, &masks.covers];
        if films
            .map(|films| films.suspect(project, variant, &clips))
            .contains(&true)
        {
            self.engine_ports.afresh().ask_again();
        }
    }

    fn show_cutouts(&mut self, starts_at_once: bool) {
        self.state.cutouts.masks.clear();
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let Some(selected) = selected else {
            return;
        };
        let has_networks = self.objects.has_networks();
        let is_exporting = self.engine_ports.attention().is_exporting();
        let around = document.forms_around(selected).into_iter();
        for clip in std::iter::once(selected).chain(around) {
            let masks = clip.all_masks().filter(|(_, mask)| mask.object().is_some());
            for (_, mask) in masks {
                let of = self.film_of(clip, mask.id());
                let state = self.cutout_state(of).unwrap_or(FilmState::Waiting);
                // Кнопку уже нажали или маску завели только что: служба вот-вот возьмётся.
                let is_soon = self.cutouts.awaits(of) || starts_at_once && self.is_unheard(of);
                let state = match state {
                    FilmState::Waiting if is_soon => FilmState::Queued,
                    state => state,
                };
                let view = match state {
                    // Считать нечем: об этом говорит предложение скачать сети.
                    FilmState::Waiting | FilmState::Queued if !has_networks => continue,
                    FilmState::Waiting => CutoutView::Waiting,
                    FilmState::Queued | FilmState::Working(_) if is_exporting => CutoutView::Paused,
                    FilmState::Queued => CutoutView::Working(0.0),
                    FilmState::Working(share) => CutoutView::Working(share),
                    FilmState::Ready => CutoutView::Ready,
                    FilmState::Failed(error) => {
                        CutoutView::Failed(notices::cutout_error_text(&error))
                    }
                };
                self.state.cutouts.masks.insert(mask.id(), view);
            }
        }
    }

    fn film_of(&self, clip: &Clip, mask: MaskId) -> FilmOf {
        FilmOf {
            variant: self.controller.variant(),
            clip: clip.id(),
            mask: Some(mask),
        }
    }

    fn cutout_state(&self, of: FilmOf) -> Option<FilmState> {
        let films = &self.engine_ports.objects().masks().cutouts;
        films.state_of(self.controller.project_turn(), of)
    }

    /// Службе о ней ещё не рассказали.
    fn is_unheard(&self, of: FilmOf) -> bool {
        self.cutout_state(of).is_none()
    }

    /// Ход накидки перед выделенным клипом.
    fn show_cover(&mut self) {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let state = selected.and_then(|clip| {
            let of = FilmOf {
                variant: self.controller.variant(),
                clip: clip.id(),
                mask: None,
            };
            let films = &self.engine_ports.objects().masks().covers;
            films.state_of(self.controller.project_turn(), of)
        });
        self.state.track_tool.veil = match state {
            None | Some(FilmState::Waiting | FilmState::Ready) => VeilView::Settled,
            Some(FilmState::Queued) => VeilView::Working(0.0),
            Some(FilmState::Working(share)) => VeilView::Working(share),
            Some(FilmState::Failed(error)) => VeilView::Failed(notices::veil_error_text(&error)),
        };
    }

    /// «Cut out» и «Try again»: эту маску вырезают сейчас и раньше остальных, даже если сразу после щелчка считать не велено.
    pub(super) fn cut_out(&mut self, mask: MaskId) {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let owner = selected.and_then(|clip| document.mask_around(clip, mask));
        let Some(of) = owner.map(|(clip, _)| self.film_of(clip, mask)) else {
            return;
        };
        if self.cutouts.awaits(of) {
            return;
        }
        let input = CutOutInput::of(of.variant, of.clip, mask);
        let work = self.controller.order(CUT_OUT, &input);
        let asked_in = self.controller.project_turn();
        let cutouts = &self.engine_ports.objects().masks().cutouts;
        cutouts.ask_for(asked_in, of);
        self.engine_ports.afresh().ask_again();
        // Остановить работу могут и не отсюда, и когда окно свёрнуто. Отпустили её — служба тут же взялась бы за ту же плёнку сама.
        let goes_on = Arc::<AtomicBool>::default();
        let (take_back, is_asked_anew) = (self.taking_back(), Arc::clone(&goes_on));
        self.controller.when_over(&work, move |state| {
            if *state == JobState::Cancelled && !is_asked_anew.load(Ordering::Acquire) {
                take_back(asked_in, of);
            }
        });
        self.cutouts.awaited.push(Awaited {
            of,
            work,
            project: asked_in,
            recipe: self.playback.cutout_recipe().clone(),
            goes_on,
        });
    }
}

#[cfg(test)]
#[path = "cutout_desk_tests.rs"]
pub(in crate::app) mod tests;
