//! Вырезание предметов: какой кадр разглядеть, что показать под рукой, что сделать с выбранным и как идёт счёт.
use super::{
    EditorApp,
    model_pair::{ModelPair, chosen},
    object_fix_desk::SceneKey,
};
use crate::{
    editor::{EditorAction, EditorCommand},
    engine::{
        cutouts::{CutoutRecipe, hint_of},
        models::ModelLibrary,
        object_finding::ObjectFinding,
        to_media_time,
    },
    model::{
        ids::{ClipId, MaskId},
        mask::{Mask, MaskObject, MaskOwner, MaskTemplate, MaskVector, ObjectClue, ObjectEdge},
        project::{Clip, MaskEdit, PictureSpot},
        time::Time,
    },
    state::{
        object_search::{CutoutView, FoundObject, ObjectsHere, PickedObject, Pointing},
        surface_search::SurfacePhase,
        track_tool::NetworkView,
    },
    ui::{inspector::LivePreview, notices},
    workspace::ObjectMaskSettings,
};
use media_engine::{
    cutouts::{
        Answer, Candidate, CutoutProgress, Hint, ObjectView, SceneOrder, outline_of, tidied,
    },
    facets::Study,
    timeline::Takes,
};
use model_store::{Catalogue, Model};
use std::collections::HashMap;

const NOTHING_HERE: &str = "Nothing to cut out here. Drag a box around the object instead.";
/// Точка относится к кадру, где показали предмет: на другом она лежала бы на чужом месте.
const OTHER_FRAME: &str = "Click on the frame where the object was picked, or use Fix by hand.";
const FIXED_BY_HAND: &str = "This frame is fixed by hand. Use Add or Remove.";

/// Места моделей в паре: та, что держит предмет, и та, что рисует край.
const HOLDER: usize = 0;
const EDGE: usize = 1;

pub(super) struct ObjectDesk {
    finder: Box<dyn ObjectFinding>,
    networks: ModelPair,
    /// Кадр, на котором стоит плеер, и когда он туда встал.
    still: Option<(Time, f64)>,
    /// Последний вопрос: рука и та же просьба на языке документа.
    asked: Option<(Pointing, MaskObject)>,
    /// Человек попросил считать, хотя сразу после щелчка это выключено.
    is_asked_to_work: bool,
    /// Для чего посчитана линия, за которую тянут край.
    pub(super) fix_scene: Option<SceneKey>,
}

fn wanted(catalogue: &Catalogue, holder: Option<&str>, edge: Option<&str>) -> [Model; 2] {
    [
        chosen(&catalogue.tracking, holder).clone(),
        chosen(&catalogue.matting, edge).clone(),
    ]
}

impl ObjectDesk {
    pub(super) fn new(
        finder: Box<dyn ObjectFinding>,
        models: Box<dyn ModelLibrary>,
        holder: Option<&str>,
        edge: Option<&str>,
    ) -> Self {
        let wanted = wanted(models.catalogue(), holder, edge);
        Self {
            finder,
            networks: ModelPair::new(models, wanted),
            still: None,
            asked: None,
            is_asked_to_work: false,
            fix_scene: None,
        }
    }

    /// Берёт модели, которые выбраны теперь. Начатое доделают прежние.
    pub(super) fn follow_settings(&mut self, holder: Option<&str>, edge: Option<&str>) {
        let wanted = wanted(self.networks.catalogue(), holder, edge);
        self.networks.choose(wanted);
    }

    fn recipe(&self, settings: &ObjectMaskSettings) -> CutoutRecipe {
        let [soft_reach, hair_reach] = settings.bands();
        CutoutRecipe {
            follower: self.networks.place(HOLDER),
            edge: self.networks.place(EDGE),
            detail: settings.edge_size(),
            soft_reach,
            hair_reach,
            hardness: settings.hardness(),
            fix_blend: settings.fix_blend(),
        }
    }

    /// Разглядывает кадр для броска на картинку и спрашивает о точке. Отдаёт, что известно сейчас.
    pub(super) fn study(&mut self, order: SceneOrder, hint: Option<Hint>) -> ObjectView {
        self.finder.look(Some(order));
        if let Some(hint) = hint {
            self.finder.ask(hint);
        }
        // Вопросы масок относились к другому разговору.
        self.asked = None;
        self.still = None;
        self.finder.view()
    }

    fn rest(&mut self) {
        self.finder.look(None);
        self.asked = None;
    }
}

impl EditorApp {
    /// Раз в кадр: двигает счёт масок и поиск под рукой.
    pub(super) fn follow_objects(&mut self, context: &egui::Context) {
        if self.objects.networks.follow_download() {
            // Те же модели нужны и слежению.
            self.tracking_network.look_at_disk();
        }
        let network = self.objects.networks.view();
        if matches!(network, NetworkView::Downloading { .. }) {
            context.request_repaint_after(self.config.background.tracking_interval);
        }
        self.state.cutouts.network = network;
        self.drive_cutouts(context);
        self.search_under_hand(context);
        self.follow_object_fixes();
        self.follow_particle_silhouettes();
    }

    pub(super) fn fetch_object_networks(&mut self) {
        self.objects.networks.fetch();
    }

    pub(super) fn stop_fetching_object_networks(&mut self) {
        self.objects.networks.stop_fetching();
    }

    /// Кнопка «Cut out»: сразу после щелчка считать не велено, а теперь можно.
    pub(super) fn cut_out_now(&mut self) {
        self.objects.is_asked_to_work = true;
    }

    /// Модель могли положить или убрать мимо программы.
    pub(super) fn look_for_object_networks(&mut self) {
        self.objects.networks.look_at_disk();
    }

    fn drive_cutouts(&mut self, context: &egui::Context) {
        let settings = self.workspace.settings().object_masks.clone();
        self.playback
            .set_cutout_recipe(self.objects.recipe(&settings));
        let may_work = settings.start_at_once || self.objects.is_asked_to_work;
        // Писать в плёнку может кто-то один, а экспорт досчитывает нужное сам.
        let is_possible = self.objects.networks.is_whole() && !self.exports.queue().has_work();
        let order = (may_work && is_possible).then(|| settings.order.making());
        let work = self.playback.cutouts_mut();
        work.allow(order);
        // Кадр, которого ждут глаза, рисуется той же видеокартой.
        let is_busy = self.playback.is_running() || self.playback.awaits_frame();
        self.playback.cutouts_mut().hold(is_busy);
        self.show_cutouts(context);
    }

    /// Рассказывает окну, как идут маски выделенного клипа.
    fn show_cutouts(&mut self, context: &egui::Context) {
        self.state.cutouts.masks.clear();
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let Some(selected) = selected else {
            return;
        };
        let around = document.forms_around(selected).into_iter().map(Clip::id);
        let clips: Vec<_> = std::iter::once(selected.id()).chain(around).collect();
        let masks = clips.iter().flat_map(|clip| {
            let own = self.cutouts_of(*clip).into_iter();
            own.map(move |(mask, takes)| (*clip, mask, takes))
        });
        let masks: Vec<_> = masks.collect();
        let mut is_working = false;
        let edited = self.state.mask_tool.edited();
        let at = self.shown_moment();
        let pictures: HashMap<_, _> = clips
            .iter()
            .filter_map(|clip| {
                Some((
                    *clip,
                    document.own_picture(*clip, at, self.controller.knowledge())?,
                ))
            })
            .collect();
        for (clip, mask, takes) in masks {
            if edited == Some(mask) {
                // Первой считается та правка, на которую сейчас смотрят.
                let shown = pictures.get(&clip);
                let main = shown.and_then(|spot| takes.main_at(to_media_time(spot.moment)));
                let first = main.unwrap_or(&takes.all()[0]).clone();
                self.playback.cutouts_mut().put_first(first);
            }
            let view = match self.playback.cutouts().progress(&takes) {
                // Считать нечем: об этом говорит предложение скачать сети.
                None if !self.objects.networks.is_whole() => continue,
                None if self.exports.queue().has_work() => CutoutView::Paused,
                None => CutoutView::Waiting,
                Some(CutoutProgress::Working(share)) => {
                    is_working = true;
                    CutoutView::Working(share)
                }
                Some(CutoutProgress::Ready) => CutoutView::Ready,
                Some(CutoutProgress::Failed(error)) => {
                    CutoutView::Failed(notices::cutout_error_text(&error))
                }
            };
            self.state.cutouts.masks.insert(mask, view);
        }
        if is_working {
            context.request_repaint_after(self.config.background.tracking_interval);
        }
    }

    /// Маски-предметы клипа вместе с заказом движку.
    pub(super) fn cutouts_of(&self, clip: ClipId) -> Vec<(MaskId, Takes)> {
        let document = self.controller.document();
        let Some(known) = document.clip(clip) else {
            return Vec::new();
        };
        let source = known
            .media_source()
            .and_then(|id| document.media_source(id));
        let Some(source) = source else {
            return Vec::new();
        };
        let shelves = self.playback.shelves();
        let masks = known.all_masks().filter_map(|(_, mask)| {
            let takes = shelves.takes(source, mask.object()?)?;
            Some((mask.id(), takes))
        });
        masks.collect()
    }

    pub(super) fn retry_cutout(&mut self, mask: MaskId) {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let owner = selected.and_then(|clip| document.mask_around(clip, mask));
        let Some(clip) = owner.map(|(clip, _)| clip.id()) else {
            return;
        };
        for (_, takes) in self.cutouts_of(clip).iter().filter(|(id, _)| *id == mask) {
            self.playback.cutouts_mut().retry(takes);
        }
    }

    /// Пока показывают новый предмет, клип виден целиком: под его масками выбирать не из чего. А пока поправляют
    /// вырезанный, спрятанное проступает бледно.
    pub(super) fn picture_for_objects(&self) -> Option<LivePreview> {
        let tool = &self.state.mask_tool;
        let document = self.controller.document();
        if let Some((clip, owner)) = tool.showing() {
            let is_masked = !document.clip(clip)?.masks().masks().is_empty();
            // Снег поверх человека мешал бы показать, где он.
            let selected = document.sole_subject(self.state.selection().clips());
            let hidden = selected
                .filter(|_| owner == MaskOwner::Silhouette)
                .filter(|selected| selected.simulation().is_some())
                .map(Clip::id);
            return (is_masked || hidden.is_some()).then(|| LivePreview::ForTracking {
                unmasked: vec![clip],
                hidden,
            });
        }
        if tool.fixing.tool().is_none() {
            tool.search.hand()?;
        }
        let clip = document.sole_subject(self.state.selection().clips())?;
        clip.masks()
            .masks()
            .iter()
            .find(|mask| Some(mask.id()) == tool.edited() && mask.object().is_some())?;
        Some(LivePreview::Revealed {
            clip: clip.id(),
            share: self.config.layout.hidden_by_mask_share,
        })
    }

    fn search_under_hand(&mut self, context: &egui::Context) {
        if self.is_aiming() {
            return;
        }
        let Some(target) = self.object_target() else {
            self.objects.rest();
            self.objects.still = None;
            return;
        };
        let at = self.shown_moment();
        let now = context.input(|input| input.time);
        let settle = self.config.background.surface_settle;
        if self.objects.still.is_none_or(|(known, _)| known != at) {
            self.objects.still = Some((at, now));
            self.objects.asked = None;
            self.state.mask_tool.search.answer(None);
        }
        let since = self.objects.still.map_or(now, |(_, since)| since);
        // Пока плеер едет, каждый кадр отменял бы разбор прошлого.
        let is_moving = self.state.player.is_playing() || now - since < settle.as_secs_f64();
        let document = self.controller.document();
        let spot = document.own_picture(target.clip, at, self.controller.knowledge());
        let order = spot.as_ref().and_then(|spot| self.scene_order(spot));
        let (Some(spot), Some(order)) = (spot, order) else {
            self.objects.rest();
            let search = &mut self.state.mask_tool.search;
            search.phase = SurfacePhase::Off;
            search.answer(None);
            search.give_up();
            return;
        };
        if is_moving {
            self.state.mask_tool.search.phase = SurfacePhase::Looking { share: 0.0 };
            context.request_repaint_after(settle);
            return;
        }
        self.objects.finder.look(Some(order));
        self.ask_about_hand(&target, &spot);
        self.show_found(&spot);
        self.take_picked_object(&target, &spot);
    }

    /// Чем занят инструмент: новый предмет или поправка вырезанного.
    fn object_target(&self) -> Option<Target> {
        let tool = &self.state.mask_tool;
        if let Some((clip, owner)) = tool.showing() {
            return Some(Target {
                clip,
                kind: TargetKind::New(owner),
            });
        }
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips())?;
        let (clip, mask) = document.mask_around(selected, tool.edited()?)?;
        // Кадр разглядывают, только когда о нём спрашивают: у простоя цена — видеопамять.
        // Уже разглядывали — держим, пока плеер стоит: следующая поправка ответит сразу.
        let is_studied = self
            .objects
            .still
            .is_some_and(|(at, _)| at == self.shown_moment());
        let is_asked = tool.search.hand().is_some() || is_studied;
        mask.object().filter(|_| is_asked).map(|_| Target {
            clip: clip.id(),
            kind: TargetKind::Known(Box::new(mask.clone())),
        })
    }

    pub(super) fn scene_order(&self, spot: &PictureSpot) -> Option<SceneOrder> {
        let source = self.controller.document().media_source(spot.source)?;
        Some(SceneOrder {
            file: source.asset_path()?.into(),
            profile: source.color().profile(),
            at: to_media_time(spot.moment),
            follower: self.objects.networks.folder(HOLDER)?,
        })
    }

    fn ask_about_hand(&mut self, target: &Target, spot: &PictureSpot) {
        let Some(hand) = self.state.mask_tool.search.hand() else {
            return;
        };
        if self
            .objects
            .asked
            .as_ref()
            .is_some_and(|(known, _)| *known == hand)
        {
            return;
        }
        let Some(place) = spot.share_at(hand.at) else {
            // Рука мимо картинки: спрашивать не о чем.
            self.state.mask_tool.search.answer(Some(ObjectsHere {
                asked: hand,
                found: Vec::new(),
                likely: 0,
            }));
            return;
        };
        let clue = ObjectClue {
            at: place,
            side: hand.side,
        };
        let object = match &target.kind {
            TargetKind::New(_) => MaskObject {
                shown_at: spot.moment,
                frame: None,
                clues: vec![clue],
                reading: None,
                edge: ObjectEdge::default(),
                fixes: Vec::new(),
            },
            TargetKind::Known(mask) => {
                let Some(known) = mask.object() else {
                    return;
                };
                if !self.is_same_frame(known.shown_at, spot.moment) {
                    self.refuse_pointing(OTHER_FRAME);
                    return;
                }
                if known.is_shown_frame_fixed() {
                    self.refuse_pointing(FIXED_BY_HAND);
                    return;
                }
                let mut object = known.clone();
                object.clues.push(clue);
                object
            }
        };
        if let Some(hint) = hint_of(&object) {
            self.objects.finder.ask(hint);
            self.objects.asked = Some((hand, object));
        }
    }

    /// Точка здесь ничего не изменит. Почему — говорим, только когда щёлкнули.
    fn refuse_pointing(&mut self, reason: &str) {
        let search = &mut self.state.mask_tool.search;
        let hand = search.hand();
        search.answer(hand.map(|asked| ObjectsHere {
            asked,
            found: Vec::new(),
            likely: 0,
        }));
        if search.take_picked().is_some() {
            self.state.notify(reason);
        }
    }

    fn is_same_frame(&self, a: Time, b: Time) -> bool {
        let rate = self.controller.document().settings().frame_rate();
        let apart = (a.ticks() - b.ticks()).abs();
        apart < rate.frame_duration().ticks()
    }

    fn show_found(&mut self, spot: &PictureSpot) {
        let view = self.objects.finder.view();
        let search = &mut self.state.mask_tool.search;
        search.phase = match view.study {
            Study::Idle => SurfacePhase::Off,
            Study::Looking { share } => SurfacePhase::Looking { share },
            Study::Ready => SurfacePhase::Ready,
            // Почему — движок уже записал.
            Study::Failed(_) => SurfacePhase::Failed,
        };
        if search.phase == SurfacePhase::Failed {
            search.give_up();
        }
        let Some((hand, object)) = &self.objects.asked else {
            return;
        };
        // Пока ответа о новой точке нет, видна прежняя подсветка: так она не мигает.
        let Some(Answer { found, likely, .. }) = view
            .under
            .filter(|answer| Some(answer.hint) == hint_of(object))
        else {
            return;
        };
        let is_shown = self.state.mask_tool.search.has_answer_about(*hand);
        if is_shown {
            return;
        }
        let found = found.iter().map(|candidate| on_frame(candidate, spot));
        self.state.mask_tool.search.answer(Some(ObjectsHere {
            asked: *hand,
            found: found.collect(),
            likely,
        }));
    }

    fn take_picked_object(&mut self, target: &Target, spot: &PictureSpot) {
        if self.controller.gesture_active() {
            return;
        }
        let search = &mut self.state.mask_tool.search;
        let asked = search.asked_on();
        let Some(picked) = search.take_picked() else {
            return;
        };
        let object = match (picked, &self.objects.asked) {
            (PickedObject::Point(hand, reading), Some((asked, object))) if hand == *asked => {
                let mut object = object.clone();
                // У одной точки прочтений несколько, и выбрано то, что подсвечено. Поправка его не меняет.
                object.reading = reading.or(object.reading);
                Some(object)
            }
            (PickedObject::Box(from, to), _) => boxed(spot, from, to),
            _ => None,
        };
        let Some(object) = object else {
            self.state.notify(NOTHING_HERE);
            return;
        };
        let edit = match &target.kind {
            TargetKind::New(owner) => {
                let document = self.controller.document();
                let stack = document
                    .clip(target.clip)
                    .and_then(|clip| clip.masks_of(*owner));
                let template = MaskTemplate::cut_out(object);
                let template = match stack {
                    Some(stack) => template.joining(stack),
                    None => template,
                };
                self.state.mask_tool.close();
                MaskEdit::Add {
                    owner: *owner,
                    template,
                }
            }
            TargetKind::Known(mask) => MaskEdit::Object {
                mask: mask.id(),
                object,
            },
        };
        self.objects.asked = None;
        let clip = target.clip;
        let command = EditorCommand::EditClipMask { clip, edit };
        self.answering(asked, |app| {
            app.apply_actions(vec![EditorAction::Command(command)]);
        });
    }
}

struct Target {
    clip: ClipId,
    kind: TargetKind,
}

enum TargetKind {
    New(MaskOwner),
    Known(Box<Mask>),
}

/// Предмет в протянутой рамке. `None` — она мимо картинки.
fn boxed(spot: &PictureSpot, from: MaskVector, to: MaskVector) -> Option<MaskObject> {
    let [a, b] = [from, to].map(|corner| spot.share_near(corner));
    let frame = [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[0].max(b[0]),
        a[1].max(b[1]),
    ];
    let is_visible = frame[2] - frame[0] > 0.0 && frame[3] - frame[1] > 0.0;
    is_visible.then(|| MaskObject {
        shown_at: spot.moment,
        frame: Some(frame),
        clues: Vec::new(),
        reading: None,
        edge: ObjectEdge::default(),
        fixes: Vec::new(),
    })
}

/// Найденный предмет на кадре проекта: линия вокруг него и заливка полосками по строкам клеток.
pub(super) fn on_frame(candidate: &Candidate, spot: &PictureSpot) -> FoundObject {
    let silhouette = tidied(&candidate.silhouette);
    let outline = outline_of(&silhouette)
        .into_iter()
        .map(|points| points.into_iter().map(|at| spot.place_of(at)).collect());
    let side = silhouette.side();
    let share = |cell: u32| cell as f32 / side as f32;
    let mut filling = Vec::new();
    for row in 0..side {
        let mut start = None;
        for column in 0..=side {
            match (start, silhouette.has_cell(column, row)) {
                (None, true) => start = Some(column),
                (Some(first), false) => {
                    let (left, right) = (share(first), share(column));
                    let (top, bottom) = (share(row), share(row + 1));
                    let corners = [[left, top], [right, top], [right, bottom], [left, bottom]];
                    filling.push(corners.map(|at| spot.place_of(at)));
                    start = None;
                }
                _ => {}
            }
        }
    }
    FoundObject {
        reading: candidate.reading.map(|reading| reading.number()),
        outline: outline.collect(),
        filling,
    }
}

#[cfg(test)]
#[path = "object_desk_tests.rs"]
pub(in crate::app) mod tests;
