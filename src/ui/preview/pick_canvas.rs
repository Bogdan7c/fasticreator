//! Щелчок по картинке выделяет то, что под курсором.
//!
//! Берётся верхний из видимых клипов. Запертые и спрятанные дорожки щелчок проходит насквозь. Клип группы
//! сначала отдаёт всю группу, а двойной щелчок заходит внутрь. С `Alt` берётся следующий снизу, с `Ctrl` и
//! `Shift` клип добавляется к выделению.
//!
//! То, что меньше кадра, можно сразу потащить. Картинка во весь кадр ждёт щелчка: иначе случайное движение
//! руки сдвигало бы съёмку.
use super::{
    canvas::{HANDLE_SIZE, ViewportTransform, clip_in_sight},
    course::Course,
    mask_canvas::paint_accent_line,
    met_canvas,
};
use crate::model::knowledge::KnownProject;
use crate::widgets::clicks::is_double_click;
use crate::{
    config::AppConfig,
    engine::{untouched_area, visible_area},
    model::{
        ids::ClipId,
        mask::MaskVector,
        project::{Clip, LaidArea},
        time::Time,
    },
    state::{
        UiState,
        canvas::{CanvasMode, CanvasOperation, ProjectPoint},
    },
    ui::timeline::{ClipChoice, choose_clip},
    widgets::hand::hand_modifiers,
};
use egui::{Modifiers, Painter, PointerButton, Pos2, Response, Ui};

/// Дрожь руки: ближе этого нажатие — щелчок, а не протяжка, точек экрана.
const TREMBLE: f32 = 2.0;
/// Рамка под курсором тоньше рамки выделения: это ещё не выбор.
const HOVER_LINE: f32 = 1.0;

/// Где и за что нажали.
#[derive(Clone, Copy, Default)]
struct Press {
    at: Pos2,
    /// Держат ручку рамки или другого инструмента: такой щелчок относится к ней.
    is_on_handle: bool,
}

/// Клип под курсором.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hit {
    clip: ClipId,
    /// Закрывает ли он весь кадр.
    is_background: bool,
}

/// Что лежит на картинке в этот момент.
pub(super) struct PickStage<'a> {
    pub(super) painter: &'a Painter,
    pub(super) viewport: ViewportTransform,
    pub(super) document: &'a KnownProject<'a>,
    pub(super) at: Time,
    pub(super) config: &'a AppConfig,
}

/// Выделяет клипы щелчком. `held` — что рука взяла у выделенного клипа в этом кадре.
pub(super) fn show(
    ui: &Ui,
    response: &Response,
    stage: &PickStage<'_>,
    held: Option<CanvasOperation>,
    state: &mut UiState,
) {
    if !state.canvas.picks_clips || state.canvas.mode() != CanvasMode::Transform {
        return;
    }
    let memory = response.id.with("pick-press");
    let modifiers = ui.input(hand_modifiers);
    if response.is_pointer_button_down_on()
        && ui.input(|input| input.pointer.primary_pressed())
        && let Some(at) = response.interact_pointer_pos()
    {
        let is_on_handle =
            held.is_some_and(|held| held != CanvasOperation::Move) || is_over_tool(ui, response);
        ui.data_mut(|data| data.insert_temp(memory, Press { at, is_on_handle }));
        if held.is_none() && !is_on_handle && modifiers.is_none() {
            grab(stage, at, state);
        }
    }
    if response.drag_stopped_by(PointerButton::Primary) {
        let press = ui.data_mut(|data| data.remove_temp::<Press>(memory));
        let at = ui.input(|input| input.pointer.interact_pos());
        let at = at.filter(|_| !is_over_tool(ui, response));
        if let Some(at) = at.filter(|at| is_click(press, *at)) {
            let is_double = is_double_click(ui.ctx(), PointerButton::Primary);
            click(stage, at, modifiers, is_double, state);
        }
    }
    if let Some(at) = response.hover_pos().filter(|_| !is_over_tool(ui, response)) {
        outline_offer(ui, stage, at, modifiers, state);
    }
}

/// Лежит ли под курсором ручка или линия другого инструмента: точка пути, край фигуры, точка вращения.
/// Нажатие принадлежит ей, а не картинке.
fn is_over_tool(ui: &Ui, response: &Response) -> bool {
    let context = ui.ctx();
    let under = context.interaction_snapshot(|widgets| widgets.contains_pointer.clone());
    under.into_iter().any(|id| {
        id != response.id
            && context
                .read_response(id)
                .is_some_and(|widget| widget.sense.interactive())
    })
}

/// Нажатие, про которое ничего не записано, целиком уместилось в одном кадре окна.
fn is_click(press: Option<Press>, released: Pos2) -> bool {
    press.is_none_or(|press| !press.is_on_handle && press.at.distance(released) <= TREMBLE)
}

/// Нажали мимо выделенного: небольшой предмет сразу в руке, и следующий кадр уже ведёт его.
fn grab(stage: &PickStage<'_>, at: Pos2, state: &mut UiState) {
    let offer = offer(stage, at, Modifiers::NONE, state.selection().clips());
    if let Some(hit) = offer.filter(|hit| !hit.is_background) {
        choose(stage, hit.clip, ClipChoice::Only, state);
    }
}

fn click(
    stage: &PickStage<'_>,
    at: Pos2,
    modifiers: Modifiers,
    is_double: bool,
    state: &mut UiState,
) {
    let selected = state.selection().clips().to_vec();
    let adds = modifiers.shift || modifiers.command || modifiers.ctrl;
    let Some(hit) = offer(stage, at, modifiers, &selected) else {
        // У пустого титра попасть не во что, но щелчок по нему не должен его терять: сейчас в нём
        // начнут печатать.
        if !adds && !is_wordless_title(stage, &selected) {
            state.clear_selection();
        }
        return;
    };
    if adds {
        choose(stage, hit.clip, ClipChoice::Toggle, state);
        return;
    }
    let clip = if is_double {
        let own = hits(stage, at).first().map_or(hit.clip, |own| own.clip);
        one_level_in(stage, own, hit.clip)
    } else {
        hit.clip
    };
    if selected != [clip] {
        choose(stage, clip, ClipChoice::Only, state);
    }
}

fn choose(stage: &PickStage<'_>, clip: ClipId, choice: ClipChoice, state: &mut UiState) {
    let linked = state.timeline.linked_tracks;
    choose_clip(state, stage.document, clip, linked, choice);
}

fn is_wordless_title(stage: &PickStage<'_>, selected: &[ClipId]) -> bool {
    let clip = stage.document.sole_subject(selected);
    let clip = clip.and_then(|clip| clip_in_sight(stage.document, clip.id(), stage.at));
    clip.is_some_and(|clip| {
        clip.text_presentation().is_some()
            && untouched_area(stage.document, clip, stage.at, stage.document.knowledge()).is_none()
    })
}

/// Что достанется щелчку: верхнее из лежащего под курсором, а с `Alt` — следующее под выделенным.
fn offer(
    stage: &PickStage<'_>,
    at: Pos2,
    modifiers: Modifiers,
    selected: &[ClipId],
) -> Option<Hit> {
    let mut offers: Vec<Hit> = Vec::new();
    for hit in hits(stage, at) {
        let clip = level_for(stage, hit.clip, selected);
        if !offers.iter().any(|offered| offered.clip == clip) {
            offers.push(Hit { clip, ..hit });
        }
    }
    let known = offers.iter().position(|hit| selected.contains(&hit.clip));
    let index = match known {
        Some(known) if modifiers.alt => (known + 1) % offers.len(),
        _ => 0,
    };
    offers.get(index).copied()
}

/// Клипы под точкой экрана, верхний первым.
fn hits(stage: &PickStage<'_>, at: Pos2) -> Vec<Hit> {
    let mut hidden = stage.document.hidden_mattes();
    hidden.extend(stage.document.particle_clips());
    let tracks = stage.document.tracks().iter();
    // На одной дорожке слоёв позже начавшийся клип лежит выше.
    let clips = tracks.flat_map(|track| track.clips().iter().rev());
    let mut found: Vec<Hit> = clips
        .filter(|clip| clip.enabled() && !clip.is_group() && clip.has_place())
        .filter(|clip| !hidden.contains(&clip.id()))
        .filter_map(|clip| clip_in_sight(stage.document, clip.id(), stage.at))
        .filter_map(|clip| {
            let is_background = under_hand(stage, clip, at)?;
            Some(Hit {
                clip: clip.id(),
                is_background,
            })
        })
        .collect();
    // Снег лежит поверх всего кадра, но щёлкают сквозь него: взять его можно с Alt или на таймлайне.
    let is_cloud = |hit: &Hit| {
        let clip = stage.document.clip(hit.clip);
        clip.is_some_and(|clip| clip.simulation().is_some())
    };
    found.sort_by_key(is_cloud);
    found
}

/// Как далеко от середины буквы за неё ещё берутся, в точках титра.
fn piece_reach(clip: &Clip, at: Time) -> f32 {
    /// Доля кегля: буквы чуть ниже его и разной ширины.
    const SHARE: f32 = 0.45;
    let text = clip.text_presentation();
    text.map_or(0.0, |text| {
        text.style_at(clip.local_time(at)).format.size * SHARE
    })
}

/// Лежит ли клип под точкой экрана и закрывает ли он при этом весь кадр. `None` — точка мимо него.
fn under_hand(stage: &PickStage<'_>, clip: &Clip, at: Pos2) -> Option<bool> {
    let sights = stage
        .document
        .sights_of(clip.id(), stage.document.knowledge());
    let shown = clip.shown_style_at(stage.at, &sights);
    if shown.opacity <= 0.0 {
        return None;
    }
    let viewport = stage.viewport.on_plane(clip.laid_at(stage.at, &sights));
    let fallen = clip.fallen_rings_at(stage.at, &sights);
    if let Some(rings) = fallen.filter(|_| clip.tether().is_none()) {
        if clip.is_drawn_in_parts() {
            let ring = |border: &Vec<MaskVector>| -> Vec<Pos2> {
                let places = border.iter();
                places
                    .map(|MaskVector { x, y }| {
                        viewport.project_to_viewport(ProjectPoint { x: *x, y: *y })
                    })
                    .collect()
            };
            // Куски мягкого титра накладываются друг на друга: каждый сам по себе.
            let mut rings = rings.iter().map(ring);
            return rings
                .any(|ring| met_canvas::is_inside(&[ring], at))
                .then_some(false);
        }
        // Упавшую букву берут за неё саму: рамка титра осталась там, где он стоял.
        let ProjectPoint { x, y } = viewport.viewport_to_project(at);
        let reach = piece_reach(clip, stage.at) * shown.scale_y() / 100.0;
        let is_near = |ring: &Vec<MaskVector>| {
            let sides = |side: fn(&MaskVector) -> f32| {
                let sides = ring.iter().map(side);
                let low = sides.clone().fold(f32::INFINITY, f32::min);
                low - reach..sides.fold(f32::NEG_INFINITY, f32::max) + reach
            };
            sides(|place| place.x).contains(&x) && sides(|place| place.y).contains(&y)
        };
        return rings.iter().any(is_near).then_some(false);
    }
    let ride = clip.ride_of_fall(stage.at, &sights);
    // Упавшее ищут там, где оно лежит, а меряют там, где стояло.
    let own = |ProjectPoint { x, y }: ProjectPoint| {
        let place = MaskVector::new(x, y);
        shown.untouched(ride.map_or(place, |ride| ride.origin(place)))
    };
    let area = visible_area(stage.document, clip, stage.at, stage.document.knowledge())?;
    let is_inside = |place: MaskVector| {
        let away = place.minus(area.center);
        away.x.abs() <= area.size.x / 2.0 && away.y.abs() <= area.size.y / 2.0
    };
    let place = own(viewport.viewport_to_project(at));
    let course = Course::of(clip, stage.at, &sights, viewport);
    let is_hit = ride.is_none() && course.is_under(at)
        || is_inside(place) && !is_in_hollow(stage, clip, &course, area, place, shown.scale_x());
    if !is_hit || !is_seen_through_matte(stage, clip, at) {
        return None;
    }
    let frame = stage.viewport.frame();
    let corners = [
        frame.left_top(),
        frame.right_top(),
        frame.right_bottom(),
        frame.left_bottom(),
    ];
    // На полточки внутрь: угол кадра и угол картинки во весь кадр — одно и то же место.
    let corners = corners.map(|corner| corner.lerp(frame.center(), 0.001));
    let covers = corners.map(|corner| is_inside(own(viewport.viewport_to_project(corner))));
    Some(covers.into_iter().all(|is_covered| is_covered))
}

/// Пустая ли здесь фигура без заливки: сквозь рамку и контур видно то, что под ними, его и берут.
fn is_in_hollow(
    stage: &PickStage<'_>,
    clip: &Clip,
    course: &Course,
    area: LaidArea,
    place: MaskVector,
    scale: f32,
) -> bool {
    let Some(shape) = clip.shape() else {
        return false;
    };
    let local = clip.local_time(stage.at);
    if shape.is_filled_at(local) {
        return false;
    }
    if !course.is_empty() {
        return true;
    }
    let frame = stage.viewport.frame().width() / stage.viewport.frame_size().width() as f32;
    // Тонкую рамку иначе было бы не поймать.
    let reach = HANDLE_SIZE / (frame * scale / 100.0).max(f32::EPSILON);
    let inner = area.size.times(0.5).minus({
        let line = shape.line_width_at(local).max(reach);
        MaskVector::new(line, line)
    });
    let away = place.minus(area.center);
    away.x.abs() < inner.x && away.y.abs() < inner.y
}

/// Виден ли клип здесь сквозь свою клип-маску: видео внутри букв берут за буквы.
fn is_seen_through_matte(stage: &PickStage<'_>, clip: &Clip, at: Pos2) -> bool {
    let Some(matte) = clip.matte().filter(|matte| !matte.is_inverted) else {
        return true;
    };
    let pieces = matte.pieces.iter();
    let mut pieces = pieces.filter_map(|piece| stage.document.clip(*piece));
    pieces
        .any(|piece| piece.timeline().contains(stage.at) && under_hand(stage, piece, at).is_some())
}

/// Группы, в которых лежит клип, от внешней к внутренней, и он сам.
fn levels(stage: &PickStage<'_>, clip: ClipId) -> Vec<ClipId> {
    let mut levels = vec![clip];
    let mut above = clip;
    while let Some(parent) = stage
        .document
        .clip(above)
        .and_then(Clip::belonging)
        .and_then(|own| own.pieces.first().copied())
        .filter(|parent| !levels.contains(parent))
    {
        above = parent;
        levels.push(parent);
    }
    levels.reverse();
    levels.retain(|level| {
        let known = clip_in_sight(stage.document, *level, stage.at);
        *level == clip || known.is_some_and(Clip::is_group)
    });
    levels
}

/// Кого из этого ряда берёт щелчок: внешнюю группу, а если человек уже внутри неё — соседа выделенного.
fn level_for(stage: &PickStage<'_>, clip: ClipId, selected: &[ClipId]) -> ClipId {
    let own = levels(stage, clip);
    let entered = selected.iter().map(|other| {
        let other = levels(stage, *other);
        let groups = &other[..other.len() - 1];
        let pairs = groups.iter().zip(&own);
        pairs.take_while(|(group, level)| group == level).count()
    });
    let depth = entered.max().unwrap_or(0);
    own[depth.min(own.len() - 1)]
}

fn one_level_in(stage: &PickStage<'_>, clip: ClipId, chosen: ClipId) -> ClipId {
    let own = levels(stage, clip);
    let index = own.iter().position(|level| *level == chosen);
    let next = index.and_then(|index| own.get(index + 1));
    next.copied().unwrap_or(chosen)
}

/// Тонкая рамка вокруг того, что возьмёт щелчок. У картинки во весь кадр её нет: рамка по краю кадра
/// ничего бы не сказала.
fn outline_offer(ui: &Ui, stage: &PickStage<'_>, at: Pos2, modifiers: Modifiers, state: &UiState) {
    if state.player.is_playing() || ui.input(|input| input.pointer.any_down()) {
        return;
    }
    let selected = state.selection().clips();
    let offer = offer(stage, at, modifiers, selected);
    let Some(hit) = offer.filter(|hit| !hit.is_background && !selected.contains(&hit.clip)) else {
        return;
    };
    let Some(clip) = stage.document.clip(hit.clip) else {
        return;
    };
    let area = if clip.is_group() {
        untouched_area(stage.document, clip, stage.at, stage.document.knowledge())
    } else {
        visible_area(stage.document, clip, stage.at, stage.document.knowledge())
    };
    let Some(area) = area else {
        return;
    };
    let sights = stage
        .document
        .sights_of(clip.id(), stage.document.knowledge());
    let shown = clip.shown_style_at(stage.at, &sights);
    let viewport = stage.viewport.on_plane(clip.laid_at(stage.at, &sights));
    let corners = area.corners().map(|corner| {
        let MaskVector { x, y } = shown.on_frame(corner);
        viewport.project_to_viewport(ProjectPoint { x, y })
    });
    // Линия замкнута: последняя точка — снова первая.
    let path = corners.iter().chain(&corners[..1]).copied().collect();
    paint_accent_line(stage.painter, stage.config, path, HOVER_LINE);
}
