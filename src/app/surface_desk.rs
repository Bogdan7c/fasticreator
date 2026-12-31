//! Поверхности под рукой: какой кадр разглядеть, что показать на нём и что сделать с выбранной.
//!
//! Кадр разглядывают, только пока открыт инструмент: рисуют рамку или ставят углы.
use super::{
    EditorApp,
    tracking_desk::{NewObject, OBJECT, Purpose, order_in},
};
use crate::{
    editor::{EditorAction, EditorCommand},
    engine::{self, surface_finding::SurfaceFinding, to_media_time},
    model::{
        ids::ClipId,
        mask::MaskVector,
        project::{LaidArea, Laying, PictureSpot, Project, TrackFor, TrackingEdit},
        time::Time,
        tracking::{Corners, FitEdit, WhenHidden},
    },
    state::surface_search::{FoundSurface, SurfacePhase, SurfacesHere},
};
use media_engine::facets::{FacetOrder, FacetView, Facets, Study};

const NOTHING_FLAT: &str = "No flat surface here. Drag a box around the object instead.";
const NO_CORNERS: &str = "No flat surface here. Drag the corners by hand.";

pub(super) struct SurfaceDesk {
    finder: Box<dyn SurfaceFinding>,
    /// Кадр, на котором стоит плеер, и когда он туда встал.
    still: Option<(Time, f64)>,
    /// Последний вопрос: точка кадра проекта и она же на картинке файла.
    asked: Option<(MaskVector, [f64; 2])>,
}

impl SurfaceDesk {
    pub(super) fn new(finder: Box<dyn SurfaceFinding>) -> Self {
        Self {
            finder,
            still: None,
            asked: None,
        }
    }

    /// Разглядывает кадр для броска на картинку и спрашивает о точке. Отдаёт, что известно сейчас.
    pub(super) fn study(&mut self, order: FacetOrder, place: [f64; 2]) -> FacetView {
        self.finder.look(Some(order));
        self.finder.point(place);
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
    /// Раз в кадр: заказывает разбор кадра, спрашивает о точке под рукой и забирает выбранное.
    pub(super) fn follow_surfaces(&mut self, context: &egui::Context) {
        if self.is_aiming() {
            return;
        }
        let tool = &self.state.track_tool;
        if !tool.is_drawing() && tool.fitted_object().is_none() {
            self.surfaces.rest();
            return;
        }
        let at = self.shown_moment();
        let now = context.input(|input| input.time);
        let settle = self.config.background.surface_settle;
        let is_new = self.surfaces.still.is_none_or(|(known, _)| known != at);
        if is_new {
            self.surfaces.still = Some((at, now));
            self.surfaces.asked = None;
            self.state.track_tool.surfaces.answer(None);
        }
        let since = self.surfaces.still.map_or(now, |(_, since)| since);
        // Пока плеер едет, каждый кадр отменял бы разбор прошлого.
        let is_moving = self.state.player.is_playing() || now - since < settle.as_secs_f64();
        let spots = self.surface_spots(at);
        let search = &mut self.state.track_tool.surfaces;
        let pointed = search.pointer().and_then(|pointer| {
            let mut spots = spots.iter();
            spots.find_map(|spot| Some((spot, pointer, spot.on_picture(pointer)?)))
        });
        let spot = pointed.map(|(spot, ..)| spot).or(spots.first()).cloned();
        let order = spot.as_ref().and_then(|spot| self.facet_order(spot));
        let (Some(spot), Some(order)) = (spot, order) else {
            self.surfaces.rest();
            let search = &mut self.state.track_tool.surfaces;
            search.phase = SurfacePhase::Off;
            search.answer(None);
            return;
        };
        if is_moving {
            self.state.track_tool.surfaces.phase = SurfacePhase::Looking { share: 0.0 };
            context.request_repaint_after(settle);
            return;
        }
        self.surfaces.finder.look(Some(order));
        if let Some((_, pointer, place)) = pointed {
            let place = [f64::from(place.x), f64::from(place.y)];
            self.surfaces.finder.point(place);
            self.surfaces.asked = Some((pointer, place));
        }
        let view = self.surfaces.finder.view();
        self.show_surfaces(&spot, view);
        self.take_picked_surface(&spot, at);
    }

    pub(super) fn shown_moment(&self) -> Time {
        let document = self.controller.document();
        document.shown_time(self.state.player.playhead())
    }

    /// Картинки, на которых сейчас ищут: под рамкой их может быть несколько, у предмета она одна.
    fn surface_spots(&self, at: Time) -> Vec<PictureSpot> {
        let document = self.controller.document();
        let tool = &self.state.track_tool;
        if let Some(subject) = tool.subject() {
            return document.pictures_to_track(subject, at, self.controller.knowledge());
        }
        let selected = document.sole_subject(self.state.selection().clips());
        let near = selected.zip(tool.fitted_object());
        near.and_then(|(clip, object)| {
            document.picture_with(clip.id(), object, at, self.controller.knowledge())
        })
        .into_iter()
        .collect()
    }

    /// `None` — нет файла или сети, которая видит рельеф.
    pub(super) fn facet_order(&self, spot: &PictureSpot) -> Option<FacetOrder> {
        let source = self.controller.document().media_source(spot.source)?;
        let (relief, cutout) = self.tracking_network.surface_folders()?;
        Some(FacetOrder {
            file: source.asset_path()?.into(),
            profile: source.color().profile(),
            at: to_media_time(spot.moment),
            relief,
            cutout,
        })
    }

    fn show_surfaces(&mut self, spot: &PictureSpot, view: FacetView) {
        let search = &mut self.state.track_tool.surfaces;
        search.phase = match view.study {
            Study::Idle => SurfacePhase::Off,
            Study::Looking { share } => SurfacePhase::Looking { share },
            Study::Ready => SurfacePhase::Ready,
            // Почему — движок уже записал; рамка и углы руками работают и так.
            Study::Failed(_) => SurfacePhase::Failed,
        };
        let Some((pointer, _)) = self.surfaces.asked else {
            return;
        };
        let answered = view
            .under
            .filter(|(at, _)| Some(*at) == self.surfaces.asked.map(|(_, place)| place));
        // Пока ответа о новой точке нет, видна прежняя подсветка: так она не мигает.
        if let Some((_, facets)) = answered {
            search.answer(Some(surfaces_here(spot, pointer, &facets)));
        }
    }

    /// Щелчок: поверхность под рукой становится предметом или отдаёт предмету свои углы.
    fn take_picked_surface(&mut self, spot: &PictureSpot, at: Time) {
        if self.controller.gesture_active() {
            return;
        }
        let Some(picked) = self.state.track_tool.surfaces.take_picked() else {
            return;
        };
        match (self.state.track_tool.subject(), picked) {
            (Some(subject), Some(surface)) => self.track_surface(subject, spot, surface, at),
            (Some(_), None) => self.state.notify(NOTHING_FLAT),
            (None, Some(surface)) => self.fit_to(surface, at),
            (None, None) => self.state.notify(NO_CORNERS),
        }
    }

    fn track_surface(
        &mut self,
        subject: TrackFor,
        spot: &PictureSpot,
        surface: FoundSurface,
        at: Time,
    ) {
        let document = self.controller.document();
        let outline = spot.outline_of(surface.on_picture);
        let place = outline.and_then(|outline| document.place_on(subject, spot, outline));
        let recognition = self
            .tracking_network
            .recognition(&self.workspace.settings().tracking);
        let document = self.controller.document();
        let order = place.and_then(|place| Some((place, order_in(document, &place, recognition)?)));
        let Some((place, order)) = order else {
            self.state.notify(super::tracking_desk::NO_FILE);
            return;
        };
        let object = NewObject {
            subject,
            seen_from: self.controller.seat(),
            at,
            place,
            name: self.free_name(document, OBJECT),
            surface: Some(surface.on_picture),
            completes: None,
            when_hidden: WhenHidden::default(),
            asked: self.turn_of_request(),
        };
        self.tracking.start(order, Purpose::New(object));
        self.state.track_tool.close();
    }

    /// Ставит углы открытого предмета по найденной поверхности.
    fn fit_to(&mut self, surface: FoundSurface, at: Time) {
        let document = self.controller.document();
        let tool = &self.state.track_tool;
        let Some(object) = tool.fitted_object() else {
            return;
        };
        let selected = document.sole_subject(self.state.selection().clips());
        let host = selected.and_then(|clip| document.host_near(clip.id(), object, at));
        let known = document.tracked_objects().get(object);
        let edit = host.zip(known).and_then(|(host, known)| {
            let shown = document.object_on_clip(
                host.id(),
                known.path(),
                known.outline(),
                self.controller.knowledge(),
            )?;
            Some(FitEdit::Put {
                at: shown.frame_from(at),
                corners: shown.surface_from_frame(at, surface.on_frame)?,
            })
        });
        match edit {
            Some(edit) => self.edit_tracking(TrackingEdit::Surface { object, edit }),
            None => self.state.notify(NO_CORNERS),
        }
    }

    /// Прямоугольник, который видно у клипа, пока его ручки не тронуты. `None` — пустой титр.
    pub(super) fn laid_area(&self, clip: ClipId, at: Time) -> Option<LaidArea> {
        self.laid_area_in(self.controller.document(), clip, at)
    }

    /// То же в чтении `document`: служба ответила о месте, которого на экране уже нет.
    pub(super) fn laid_area_in(
        &self,
        document: &Project,
        clip: ClipId,
        at: Time,
    ) -> Option<LaidArea> {
        let clip = document.clip(clip)?;
        // В первый миг графика ещё не выросла и не выехала. Место ей нужно по тому, какой она станет.
        let at = match clip.compound() {
            Some(_) => Time::from_ticks(clip.start().ticks() + clip.duration().ticks() / 2),
            None => at,
        };
        engine::untouched_area(document, clip, at, self.controller.knowledge())
    }

    /// Кнопки «Fit inside» и «Fill»: клип встаёт на поверхность, за которой уже едет.
    pub(super) fn lay_on_surface(&mut self, clip: ClipId, laying: Laying) {
        let at = self.shown_moment();
        let Some(area) = self.laid_area(clip, at) else {
            return;
        };
        let edit = TrackingEdit::Lay {
            clip,
            laying,
            area,
            at,
        };
        let edit = EditorCommand::EditTracking(edit);
        self.apply_actions(vec![EditorAction::Command(edit)]);
    }
}

/// Найденное под точкой `at` — на кадре проекта.
pub(super) fn surfaces_here(spot: &PictureSpot, at: MaskVector, facets: &Facets) -> SurfacesHere {
    let found = facets.found.iter().filter_map(|facet| {
        let on_picture = Corners::from(facet.corners).sound()?;
        Some(FoundSurface {
            on_frame: spot.on_frame(on_picture),
            on_picture,
        })
    });
    SurfacesHere {
        at,
        found: found.collect(),
        likely: facets.likely,
    }
}

#[cfg(test)]
#[path = "surface_desk_tests.rs"]
mod tests;
