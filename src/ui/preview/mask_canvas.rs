//! Маска поверх кадра: рисование ручек, перетаскивание, контекстное меню и новый контур.
//!
//! Геометрию считает [`super::mask_figure`]; здесь ввод egui превращается в команды.
use super::{
    canvas::{
        CROP_BUTTON_WIDTH, CanvasPlacement, ViewportTransform, clip_in_sight, overlay_button,
    },
    color_mask_canvas::{self, ColorMask},
    hint,
    mask_figure::{
        BendRule, DragRule, MaskFigure, MaskHit, SidePlace, dragged, from_screen, to_screen,
        toggled_corner,
    },
    object_canvas, object_fix_canvas,
    pick_ring::PickArea,
    track_canvas::Brush,
};
use crate::model::knowledge::KnownProject;
use crate::widgets::clicks::Clicks as _;
use crate::{
    config::AppConfig,
    editor::{
        EditorAction, EditorCommand, follow_edit::commands_for_shown_mask, mask_edit::MaskChange,
        style_edit::EditMoment,
    },
    model::{
        ids::MaskId,
        mask::{
            Contour, ContourEdit, ContourPoint, MaskAnchor, MaskLook, MaskOwner, MaskPlane,
            MaskShape,
        },
        project::{Clip, ClipSights, MaskEdit, Project},
    },
    state::{
        UiState,
        last_choice::LastChoice,
        mask_tool::{ContourDraft, MaskGesture, MaskGrip},
    },
    widgets::menu::{MENU_WIDTH, menu_row, menu_separator},
};
use egui::{
    Color32, CursorIcon, Painter, Popup, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2,
    WidgetInfo, WidgetType,
};

const HANDLE_RADIUS: f32 = 5.0;
const BEND_RADIUS: f32 = 3.5;
/// Ближе этого к первой точке щелчок замыкает контур.
const CLOSING_RADIUS: f32 = 10.0;
/// Меньшее движение — дрожание руки, а не изгиб.
const BEND_THRESHOLD: f32 = 4.0;
const CURVE_STEPS: usize = 24;
const DASH: f32 = 5.0;
/// Тёмная подложка под линиями: ширина с каждой стороны и плотность.
const SHADE_WIDTH: f32 = 1.0;
const SHADE: f32 = 0.55;
const DRAWING_HINT: &str = "Click to add points, drag to bend. Click the first point to close.";

/// Рисует открытую маску и отдаёт правки. `None` — инструмент закрыт, просмотр свободен.
pub(super) fn show(
    ui: &mut Ui,
    placement: &CanvasPlacement,
    viewport: ViewportTransform,
    state: &mut UiState,
    document: &KnownProject<'_>,
    config: &AppConfig,
) -> Option<Vec<EditorAction>> {
    if !state.mask_tool.is_open() {
        return None;
    }
    // Выделили другой клип или маску удалили: инструменту больше нечего править.
    let Some(clip) = owner_of_tool(state, document) else {
        state.mask_tool.close();
        return None;
    };
    let is_new = state.mask_tool.draft().is_some() || state.mask_tool.showing().is_some();
    let (label, name) = if is_new {
        ("Cancel", "Cancel mask")
    } else {
        ("Done", "Finish mask")
    };
    let controls = placement.controls;
    let button = controls.with_min_x(controls.right() - CROP_BUTTON_WIDTH);
    if overlay_button(ui, button, label, name, !is_new, config).clicked() {
        state.leave_mask();
        return Some(Vec::new());
    }
    let mut stage = Stage {
        response: ui.interact(
            placement.stage,
            ui.make_persistent_id("preview_mask_overlay"),
            Sense::click_and_drag(),
        ),
        painter: ui.painter().with_clip_rect(placement.stage),
        area: placement.stage,
        viewport,
        config,
        sights: document.sights_of(clip.id(), document.knowledge()),
        actions: Vec::new(),
    };
    stage
        .response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Mask on the frame"));
    let at = document.shown_time(state.player.playhead());
    // Курсор ушёл с клипа: маски на экране нет, но инструмент ждёт возвращения.
    if clip_in_sight(document, clip.id(), at).is_some() {
        let moment = EditMoment::new(document, at);
        if let Some(mask) = state.mask_tool.edited() {
            state.see(LastChoice::Mask(mask));
        }
        match state.mask_tool.edited() {
            Some(id) => match clip.mask(id) {
                Some(mask) if mask.shape() == MaskShape::Color => {
                    let edited = ColorMask {
                        document,
                        clip,
                        mask,
                        moment,
                    };
                    let area = PickArea {
                        frame: viewport.frame(),
                        visible: placement.stage,
                    };
                    let actions = color_mask_canvas::follow(
                        ui,
                        &stage.response,
                        area,
                        state,
                        &edited,
                        config,
                    );
                    stage.actions.extend(actions);
                }
                Some(mask) if mask.shape() == MaskShape::Object => {
                    if stage.pressed(ui) {
                        state.return_to_mask();
                    }
                    let (response, area) = (&stage.response, stage.area);
                    let turn = state.choice_turn();
                    let tool = &mut state.mask_tool;
                    let brush = stage.brush();
                    match tool.fixing.tool() {
                        Some(tool_in_hand) => {
                            tool.search.leave();
                            let fixing = &mut tool.fixing;
                            object_fix_canvas::show(
                                ui,
                                response,
                                &brush,
                                area,
                                fixing,
                                tool_in_hand,
                            );
                        }
                        None => {
                            let search = (&mut tool.search, turn);
                            object_canvas::refine(ui, response, &brush, area, search);
                        }
                    }
                }
                Some(_) | None => stage.edit(ui, state, clip, id, moment),
            },
            None if state.mask_tool.showing().is_some() => {
                let turn = state.choice_turn();
                let network = &state.cutouts.network;
                let search = &mut state.mask_tool.search;
                object_canvas::point_out(
                    ui,
                    &stage.response,
                    &stage.brush(),
                    stage.area,
                    (search, turn),
                    network,
                );
            }
            None => stage.draw(ui, state, clip, moment),
        }
    }
    Some(stage.actions)
}

/// Клип, к которому относится открытый инструмент, пока выделен он или частицы, которым нужен его силуэт.
fn owner_of_tool<'a>(state: &UiState, document: &'a Project) -> Option<&'a Clip> {
    let clip = document.sole_subject(state.selection().clips())?;
    let tool = &state.mask_tool;
    if let Some(mask) = tool.edited() {
        return document.mask_around(clip, mask).map(|(owner, _)| owner);
    }
    let draft = tool.draft().map(|draft| (draft.clip(), draft.owner()));
    let (wanted, owner) = tool.showing().or(draft)?;
    if wanted == clip.id() {
        return clip.masks_of(owner).map(|_| clip);
    }
    let mut around = document.forms_around(clip).into_iter();
    around.find(|other| owner == MaskOwner::Silhouette && other.id() == wanted)
}

/// Кадр просмотра, в котором рисуют и правят маску.
struct Stage<'a> {
    response: Response,
    painter: Painter,
    area: Rect,
    viewport: ViewportTransform,
    config: &'a AppConfig,
    /// Предметы, за которыми едут клип и маска: ручки стоят там, где маску видно.
    sights: ClipSights,
    actions: Vec<EditorAction>,
}

impl Stage<'_> {
    /// Кисть для подсветки предметов: она рисует в координатах кадра проекта.
    fn brush(&self) -> Brush<'_> {
        Brush {
            painter: self.painter.clone(),
            viewport: self.viewport,
            config: self.config,
        }
    }

    /// Экран в тех координатах, где стоит маска: приклеенная к клипу лежит вместе с ним.
    fn view_of(&self, anchor: MaskAnchor, clip: &Clip, moment: EditMoment) -> ViewportTransform {
        match anchor {
            MaskAnchor::Clip => {
                let laid = clip.laid_at(moment.at(), &self.sights);
                self.viewport.on_plane(laid)
            }
            MaskAnchor::Frame => self.viewport,
        }
    }

    fn edit(&mut self, ui: &Ui, state: &mut UiState, clip: &Clip, id: MaskId, moment: EditMoment) {
        let Some(mask) = clip.mask(id) else {
            return;
        };
        let look = clip.shown_mask_at(mask, moment.at(), &self.sights);
        let clip_look = clip.shown_style_at(moment.at(), &self.sights);
        let figure = MaskFigure {
            look: &look,
            plane: MaskPlane::new(look.settings.anchor, &clip_look),
            viewport: self.view_of(look.settings.anchor, clip, moment),
            stage: self.area,
        };
        let hovered = self.response.hover_pos().and_then(|at| figure.hit(at));
        let chosen = match state.last_choice() {
            chosen @ LastChoice::MaskPoint { mask, index } if mask == id => {
                state.see(chosen);
                Some(index)
            }
            _ => None,
        };
        self.paint_figure(
            &figure,
            hovered.filter(|_| state.mask_tool.gesture().is_none()),
            chosen,
        );
        if let Some(hit) = hovered {
            ui.set_cursor_icon(cursor(hit));
        }
        self.follow_pointer(ui, state, clip, id, &figure);
        self.drag(ui, state, clip, id, moment);
        if self.response.was_double_clicked()
            && let Some(MaskHit::Grip(MaskGrip::Point(index))) = hovered
        {
            self.change(clip, id, moment, &toggled_corner(&look, index));
        }
        self.context_menu(ui, clip, id, moment, &look, hovered);
    }

    /// Начинает жест в кадре нажатия: точка захвата не успевает сдвинуться.
    fn follow_pointer(
        &mut self,
        ui: &Ui,
        state: &mut UiState,
        clip: &Clip,
        id: MaskId,
        figure: &MaskFigure<'_>,
    ) {
        if !self.pressed(ui) || state.mask_tool.gesture().is_some() {
            return;
        }
        let Some(pointer) = self.response.interact_pointer_pos() else {
            return;
        };
        let mut start = figure.look.clone();
        let start_pointer = figure.pointer_on_plane(pointer);
        match figure.hit(pointer) {
            None => {}
            Some(MaskHit::Grip(grip)) => {
                self.actions.push(EditorAction::BeginGesture);
                state.hold_mask(MaskGesture {
                    mask: id,
                    grip,
                    start_pointer,
                    start,
                });
            }
            Some(MaskHit::NewPoint(SidePlace { side, share, .. })) => {
                // Новая точка сразу в руке: щелчок ставит её, протяжка тут же двигает.
                let Some(contour) = start.contour.with_point(side, share) else {
                    return;
                };
                start.contour = contour;
                let edit = ContourEdit::Insert { side, share };
                self.actions.push(EditorAction::BeginGesture);
                self.edit_mask(clip, MaskEdit::Points { mask: id, edit });
                let index = side + 1;
                let gesture = MaskGesture {
                    mask: id,
                    grip: MaskGrip::Point(index),
                    start_pointer,
                    start,
                };
                state.hold_placed_point(gesture, index);
            }
        }
    }

    fn drag(&mut self, ui: &Ui, state: &mut UiState, clip: &Clip, id: MaskId, moment: EditMoment) {
        let Some(gesture) = state.mask_tool.gesture() else {
            return;
        };
        if gesture.mask == id
            && let Some(pointer) = self.response.interact_pointer_pos()
            && ui.input(|input| input.pointer.delta() != Vec2::ZERO)
        {
            let modifiers = ui.input(|input| input.modifiers);
            let rule = if modifiers.shift {
                DragRule::Strict
            } else {
                DragRule::Free
            };
            let bend = if modifiers.alt {
                BendRule::Break
            } else {
                BendRule::Smooth
            };
            let clip_look = clip.shown_style_at(moment.at(), &self.sights);
            let plane = MaskPlane::new(gesture.start.settings.anchor, &clip_look);
            let viewport = self.view_of(gesture.start.settings.anchor, clip, moment);
            let place = from_screen(viewport, plane, pointer);
            let change = dragged(gesture, place, rule, bend);
            self.change(clip, id, moment, &change);
        }
        if !ui.input(|input| input.pointer.primary_down()) {
            state.mask_tool.finish_gesture();
            self.actions.push(EditorAction::CommitGesture);
        }
    }

    fn context_menu(
        &mut self,
        ui: &Ui,
        clip: &Clip,
        id: MaskId,
        moment: EditMoment,
        look: &MaskLook,
        hovered: Option<MaskHit>,
    ) {
        // Меню живёт много кадров, а указатель уходит на его пункты: точку помним с нажатия.
        let memory = self.response.id.with("menu-point");
        if self.response.secondary_clicked() {
            let point = match hovered {
                Some(MaskHit::Grip(MaskGrip::Point(index))) => Some(index),
                _ => None,
            };
            ui.data_mut(|data| data.insert_temp(memory, point));
        }
        let point = ui.data(|data| data.get_temp::<Option<usize>>(memory));
        let points = look.contour.points();
        let point = point.flatten().filter(|index| *index < points.len());
        let mut chosen = None;
        Popup::context_menu(&self.response).show(|menu| {
            menu.set_min_width(MENU_WIDTH);
            menu.spacing_mut().item_spacing.y = 2.0;
            if let Some(index) = point {
                let label = if points[index].is_corner() {
                    "Make smooth"
                } else {
                    "Make corner"
                };
                if menu_row(menu, label, self.config).clicked() {
                    chosen = Some(MenuChoice::ToggleCorner(index));
                }
                // Без третьей точки у контура не осталось бы площади.
                if points.len() > Contour::MIN_POINTS
                    && menu_row(menu, "Delete point", self.config).clicked()
                {
                    chosen = Some(MenuChoice::DeletePoint(index));
                }
                menu_separator(menu, self.config);
            }
            if menu_row(menu, "Delete mask", self.config).clicked() {
                chosen = Some(MenuChoice::DeleteMask);
            }
        });
        match chosen {
            None => {}
            Some(MenuChoice::ToggleCorner(index)) => {
                self.change(clip, id, moment, &toggled_corner(look, index));
            }
            Some(MenuChoice::DeletePoint(index)) => {
                let edit = ContourEdit::Remove { index };
                self.edit_mask(clip, MaskEdit::Points { mask: id, edit });
            }
            Some(MenuChoice::DeleteMask) => self.edit_mask(clip, MaskEdit::Remove { mask: id }),
        }
    }

    /// Новый контур: щелчки ставят точки, щелчок по первой замыкает.
    fn draw(&mut self, ui: &Ui, state: &mut UiState, clip: &Clip, moment: EditMoment) {
        // Новая маска приклеена к клипу, поэтому и рисуется в его плоскости.
        let anchor = MaskAnchor::default();
        let plane = MaskPlane::new(anchor, &clip.shown_style_at(moment.at(), &self.sights));
        let viewport = self.view_of(anchor, clip, moment);
        let screen = |place| to_screen(viewport, plane, place);
        let Some(draft) = state.mask_tool.draft() else {
            return;
        };
        let pointer = self.response.interact_pointer_pos();
        if self.pressed(ui)
            && let Some(pointer) = pointer
        {
            if closes(draft, pointer, screen)
                && let Some(template) = draft.template_for(clip)
            {
                let owner = draft.owner();
                self.edit_mask(clip, MaskEdit::Add { owner, template });
                state.mask_tool.close();
                return;
            }
            state.place_contour_point(from_screen(viewport, plane, pointer));
        }
        let Some(draft) = state.mask_tool.draft_mut() else {
            return;
        };
        if draft.is_bending() {
            if ui.input(|input| input.pointer.primary_down()) {
                let last = draft.points().last().map(|point| screen(point.position));
                if let (Some(last), Some(pointer)) = (last, pointer) {
                    let bends = last.distance(pointer) >= BEND_THRESHOLD;
                    draft.bend(bends.then(|| from_screen(viewport, plane, pointer)));
                }
            } else {
                draft.release();
            }
        }
        ui.set_cursor_icon(CursorIcon::Crosshair);
        state.see(LastChoice::Contour);
        let Some(draft) = state.mask_tool.draft() else {
            return;
        };
        let ahead = self.response.hover_pos().filter(|_| !draft.is_bending());
        self.paint_draft(draft, ahead, plane);
    }

    fn pressed(&self, ui: &Ui) -> bool {
        self.response.is_pointer_button_down_on()
            && ui.input(|input| input.pointer.primary_pressed())
    }

    fn change(&mut self, clip: &Clip, mask: MaskId, moment: EditMoment, change: &MaskChange) {
        let commands = commands_for_shown_mask(clip, &self.sights, mask, moment, change.clone());
        let actions = commands.into_iter().map(EditorAction::Command);
        self.actions.extend(actions);
    }

    fn edit_mask(&mut self, clip: &Clip, edit: MaskEdit) {
        let command = EditorCommand::EditClipMask {
            clip: clip.id(),
            edit,
        };
        self.actions.push(EditorAction::Command(command));
    }

    fn paint_line(&self, path: Vec<Pos2>, width: f32) {
        paint_accent_line(&self.painter, self.config, path, width);
    }

    fn paint_accent_dot(&self, place: Pos2, radius: f32) {
        let theme = &self.config.theme;
        let shade = Stroke::new(SHADE_WIDTH, theme.stage_bg);
        self.painter.circle(place, radius, theme.accent, shade);
    }

    /// `chosen` — номер выбранной точки контура.
    fn paint_figure(
        &self,
        figure: &MaskFigure<'_>,
        hovered: Option<MaskHit>,
        chosen: Option<usize>,
    ) {
        let theme = &self.config.theme;
        let line = Stroke::new(1.5, theme.accent);
        let thin = Stroke::new(1.0, theme.accent);
        let is_open = figure.look.shape == MaskShape::Line;
        let mut outline = figure.outline();
        if !is_open {
            outline.extend(outline.first().copied());
        }
        self.paint_line(outline, 1.5);
        if let Some(mut soft) = figure.soft_outline() {
            if !is_open {
                soft.extend(soft.first().copied());
            }
            // Концы линии далеко за окном: штрихи нужны только в видимой его части.
            let visible = if is_open {
                clipped(&soft, self.area)
            } else {
                Some(soft)
            };
            if let Some(path) = visible {
                self.painter
                    .extend(Shape::dashed_line(&path, thin, DASH, DASH));
            }
        }
        if let Some(frame) = figure.frame() {
            // Рамка бледнее контура: она только показывает, за что тянуть его целиком.
            let faint = Stroke::new(1.0, theme.accent.gamma_multiply(0.45));
            self.painter.add(Shape::closed_line(frame.to_vec(), faint));
        }
        self.paint_line(figure.rotation_arm().to_vec(), 1.0);
        for arm in figure.bend_arms() {
            self.paint_line(arm.to_vec(), 1.0);
        }
        if let Some([from, to]) = figure.line_arrow() {
            self.painter.arrow(from, to - from, line);
            self.painter
                .circle_filled(from, HANDLE_RADIUS, theme.overlay_text);
        }
        let points = figure.look.contour.points();
        for (grip, place) in figure.handles() {
            match grip {
                MaskGrip::Rotate => {
                    self.paint_accent_dot(place, HANDLE_RADIUS);
                }
                MaskGrip::Feather => {
                    let ring = Stroke::new(2.0, theme.accent);
                    self.painter
                        .circle(place, HANDLE_RADIUS, theme.stage_bg, ring);
                }
                MaskGrip::Bend { .. } => {
                    self.paint_accent_dot(place, BEND_RADIUS);
                }
                MaskGrip::Point(index) => {
                    let is_corner = points.get(index).is_some_and(ContourPoint::is_corner);
                    let ink = if chosen == Some(index) {
                        theme.accent
                    } else {
                        theme.overlay_text
                    };
                    self.paint_point(place, is_corner, ink);
                }
                MaskGrip::Side { .. } | MaskGrip::Scale => {
                    self.painter
                        .circle(place, HANDLE_RADIUS, theme.overlay_text, thin);
                }
                MaskGrip::Body => {}
            }
        }
        // Призрак точки говорит, что щелчок по стороне её поставит.
        if let Some(MaskHit::NewPoint(place)) = hovered {
            self.painter.circle_stroke(place.at, HANDLE_RADIUS, line);
        }
    }

    /// Угол — квадрат, плавная точка — кружок.
    fn paint_point(&self, place: Pos2, is_corner: bool, ink: Color32) {
        let theme = &self.config.theme;
        let edge = Stroke::new(1.0, theme.accent);
        if is_corner {
            let square = Rect::from_center_size(place, Vec2::splat(HANDLE_RADIUS * 1.8));
            self.painter.rect_filled(square, 1.0, ink);
            let kind = egui::StrokeKind::Outside;
            self.painter.rect_stroke(square, 1.0, edge, kind);
        } else {
            self.painter.circle(place, HANDLE_RADIUS, ink, edge);
        }
    }

    fn paint_draft(&self, draft: &ContourDraft, ahead: Option<Pos2>, plane: MaskPlane) {
        let theme = &self.config.theme;
        let line = Stroke::new(1.5, theme.accent);
        let screen = |place| to_screen(self.viewport, plane, place);
        let points = draft.points();
        for sides in points.windows(2) {
            self.paint_line(side(&sides[0], &sides[1], screen), 1.5);
        }
        let closing = ahead.is_some_and(|at| closes(draft, at, screen));
        if let (Some(last), Some(at)) = (points.last(), ahead) {
            // Следующая сторона тянется за мышью, а у первой точки — уже к ней.
            let next = match points.first() {
                Some(first) if closing => *first,
                _ => ContourPoint::corner(from_screen(self.viewport, plane, at)),
            };
            let path = side(last, &next, screen);
            self.painter
                .extend(Shape::dashed_line(&path, line, DASH, DASH));
        }
        if let Some(last) = points.last().filter(|point| !point.is_corner()) {
            let ends = [last.handle_in, last.handle_out].map(|end| screen(last.position.plus(end)));
            self.paint_line(ends.to_vec(), 1.0);
            for end in ends {
                self.paint_accent_dot(end, BEND_RADIUS);
            }
        }
        for point in points {
            self.paint_point(
                screen(point.position),
                point.is_corner(),
                theme.overlay_text,
            );
        }
        if closing && let Some(first) = points.first() {
            self.painter
                .circle_stroke(screen(first.position), CLOSING_RADIUS, line);
        }
        hint::paint(&self.painter, self.area, DRAWING_HINT, self.config);
    }
}

/// Выбор в контекстном меню маски.
#[derive(Clone, Copy)]
enum MenuChoice {
    ToggleCorner(usize),
    DeletePoint(usize),
    DeleteMask,
}

/// Замкнёт ли контур щелчок в `at`.
fn closes(
    draft: &ContourDraft,
    at: Pos2,
    screen: impl Fn(crate::model::mask::MaskVector) -> Pos2,
) -> bool {
    let first = draft.points().first().map(|point| screen(point.position));
    draft.template().is_some() && first.is_some_and(|first| first.distance(at) <= CLOSING_RADIUS)
}

fn side(
    from: &ContourPoint,
    to: &ContourPoint,
    screen: impl Fn(crate::model::mask::MaskVector) -> Pos2,
) -> Vec<Pos2> {
    let shares = (0..=CURVE_STEPS).map(|step| step as f32 / CURVE_STEPS as f32);
    shares
        .map(|share| screen(from.place_toward(to, share)))
        .collect()
}

/// Часть отрезка внутри `area`.
fn clipped(line: &[Pos2], area: Rect) -> Option<Vec<Pos2>> {
    let [from, to] = line else {
        return None;
    };
    let along = *to - *from;
    let (mut start, mut end) = (0.0_f32, 1.0_f32);
    for (origin, step, min, max) in [
        (from.x, along.x, area.left(), area.right()),
        (from.y, along.y, area.top(), area.bottom()),
    ] {
        if step.abs() <= f32::EPSILON {
            if !(min..=max).contains(&origin) {
                return None;
            }
            continue;
        }
        let (a, b) = ((min - origin) / step, (max - origin) / step);
        start = start.max(a.min(b));
        end = end.min(a.max(b));
    }
    (start < end).then(|| vec![*from + along * start, *from + along * end])
}

const fn cursor(hit: MaskHit) -> CursorIcon {
    match hit {
        MaskHit::NewPoint(_) => CursorIcon::Copy,
        MaskHit::Grip(grip) => match grip {
            MaskGrip::Body => CursorIcon::Grab,
            MaskGrip::Rotate => CursorIcon::Crosshair,
            MaskGrip::Side { horizontal: 0, .. } => CursorIcon::ResizeVertical,
            MaskGrip::Side { vertical: 0, .. } => CursorIcon::ResizeHorizontal,
            MaskGrip::Side { .. } | MaskGrip::Scale => CursorIcon::ResizeNwSe,
            MaskGrip::Feather => CursorIcon::ResizeVertical,
            MaskGrip::Point(_) | MaskGrip::Bend { .. } => CursorIcon::Move,
        },
    }
}

/// Акцентная линия с тёмной подложкой: иначе она теряется на картинке того же цвета.
pub(super) fn paint_accent_line(
    painter: &Painter,
    config: &AppConfig,
    path: Vec<Pos2>,
    width: f32,
) {
    let theme = &config.theme;
    let shade = Stroke::new(
        width + 2.0 * SHADE_WIDTH,
        theme.stage_bg.gamma_multiply(SHADE),
    );
    painter.add(Shape::line(path.clone(), shade));
    painter.add(Shape::line(path, Stroke::new(width, theme.accent)));
}
