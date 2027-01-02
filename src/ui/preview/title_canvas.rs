//! Набор титра прямо в просмотре: двойной щелчок ставит курсор в буквы кадра.
//!
//! Модуль рисует только курсор, выделение и рамку. Сами буквы рисует движок, а места букв
//! берутся из того же набора, поэтому при повороте и масштабе клипа курсор не отстаёт.
use super::{
    canvas::{
        CROP_BUTTON_WIDTH, CanvasPlacement, ObjectGeometry, ViewportTransform, clip_in_sight,
        overlay_button,
    },
    title_keys::{self, Intent},
};
use crate::model::knowledge::KnownProject;
use crate::widgets::clicks::Clicks as _;
use crate::widgets::deadline::wake_after;
use crate::widgets::hand::hand_modifiers;
use crate::widgets::keyboard::take_keyboard;
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    engine::titles::letters_on_frame,
    model::{
        ids::ClipId,
        project::{Clip, ClipContent},
        settings::FrameSize,
        text::{TextEdit, TextPresentation, TextStyle},
        time::Time,
    },
    state::{UiState, canvas::CanvasMode, title_tool::Writing},
};
use egui::{
    CursorIcon, EventFilter, IMEPurpose, Id, Painter, Popup, Pos2, Rect, Response, Sense, Shape,
    Stroke, Ui, Vec2, WidgetInfo, WidgetType, output::IMEOutput,
};
use lettering::{Pick, Rect as LetterRect, Typeset};
use std::time::Duration;

/// Толщина курсора и рамки на экране, точек.
const CARET_WIDTH: f32 = 2.0;
const FRAME_WIDTH: f32 = 1.0;
/// Насколько рамка отступает от букв, точек экрана.
const FRAME_MARGIN: f32 = 8.0;
/// Тёмная подложка: курсор виден и на белой картинке.
const SHADE_WIDTH: f32 = 1.0;
const SHADE: f32 = 0.55;
const SELECTION_OPACITY: f32 = 0.4;
/// Сколько курсор горит и сколько погашен.
const BLINK: f64 = 0.5;
/// Попасть щелчком можно и чуть мимо буквы: доля кегля.
const HIT_MARGIN: f32 = 0.25;

/// Набранный титр на своём месте в просмотре.
struct Title {
    clip: ClipId,
    text: String,
    presentation: TextPresentation,
    /// Вид титра на курсоре монтажа: размер мог быть анимирован.
    style: TextStyle,
    frame: FrameSize,
    geometry: ObjectGeometry,
    viewport: ViewportTransform,
    set: Typeset,
    /// Угол полосы букв относительно середины кадра.
    origin: Vec2,
}

impl Title {
    fn new(
        document: &KnownProject<'_>,
        clip: &Clip,
        at: Time,
        viewport: ViewportTransform,
    ) -> Option<Self> {
        let ClipContent::Text { text } = clip.content() else {
            return None;
        };
        let presentation = clip.text_presentation()?.clone();
        let style = presentation.style_at(clip.local_time(at));
        let frame = viewport.frame_size();
        // Титр мог уехать за предметом: курсор ставят в те буквы, которые видны.
        let sights = document.sights_of(clip.id(), document.knowledge());
        let shown = clip.shown_style_at(at, &sights);
        let viewport = viewport.on_plane(clip.laid_at(at, &sights));
        let geometry = ObjectGeometry::from_style(&shown, frame);
        let (set, origin) = place_letters(text, &presentation, &style, frame);
        Some(Self {
            clip: clip.id(),
            text: text.clone(),
            presentation,
            style,
            frame,
            geometry,
            viewport,
            set,
            origin,
        })
    }

    /// Во сколько раз клип увеличил свой кадр по каждой оси.
    fn scale(&self) -> Vec2 {
        let frame = Vec2::new(self.frame.width() as f32, self.frame.height() as f32);
        (self.geometry.half_size * 2.0 / frame).max(Vec2::splat(f32::EPSILON))
    }

    /// Точка набора на экране.
    fn on_screen(&self, x: f32, y: f32) -> Pos2 {
        let local = (Vec2::new(x, y) + self.origin) * self.scale();
        let project = self.geometry.local_to_project(local);
        self.viewport.project_to_viewport(project)
    }

    /// Точка экрана в координатах набора.
    fn in_letters(&self, screen: Pos2) -> Vec2 {
        let project = self.viewport.viewport_to_project(screen);
        self.geometry.project_to_local(project) / self.scale() - self.origin
    }

    /// Углы прямоугольника набора на экране: у повёрнутого титра он не параллелен окну.
    fn corners(&self, area: LetterRect) -> Vec<Pos2> {
        [
            (area.left, area.top),
            (area.right, area.top),
            (area.right, area.bottom),
            (area.left, area.bottom),
        ]
        .map(|(x, y)| self.on_screen(x, y))
        .to_vec()
    }

    /// Где нажатие относится к тексту: вместе с пустыми строками и пробелами в их конце, ведь
    /// курсор стоит и там.
    fn touch_area(&self) -> LetterRect {
        self.set.lines.iter().fold(self.area(), |area, line| {
            let line_text = &self.text[line.range.clone()];
            let end = line.range.start + line_text.trim_end_matches(['\n', '\r']).len();
            let caret = self.set.caret_place(self.set.caret_before(end), 0.0);
            LetterRect {
                left: area.left.min(caret.left),
                top: area.top.min(line.bounds.top),
                right: area.right.max(caret.right),
                bottom: area.bottom.max(line.bounds.bottom),
            }
        })
    }

    /// Место букв; у пустого титра — место курсора.
    fn area(&self) -> LetterRect {
        let empty = || self.set.caret_place(self.set.caret_before(0), 0.0);
        self.set.bounds().unwrap_or_else(empty)
    }

    fn has_letters_at(&self, screen: Pos2) -> bool {
        let point = self.in_letters(screen);
        let area = grown(self.touch_area(), self.style.format.size * HIT_MARGIN);
        (area.left..=area.right).contains(&point.x) && (area.top..=area.bottom).contains(&point.y)
    }

    /// Сколько единиц набора в одной точке экрана.
    fn letter_units(&self, points: f32) -> f32 {
        let step = self.on_screen(1.0, 0.0) - self.on_screen(0.0, 0.0);
        points / step.length().max(f32::EPSILON)
    }

    /// Меняет текст у себя, не дожидаясь документа: в одном кадре окна бывает несколько нажатий.
    fn edit(&mut self, edit: TextEdit) -> Option<EditorAction> {
        if let Err(error) = self.presentation.edit(&mut self.text, edit.clone()) {
            eprintln!("Typing on the frame: {error:?}");
            return None;
        }
        (self.set, self.origin) =
            place_letters(&self.text, &self.presentation, &self.style, self.frame);
        Some(EditorAction::Command(EditorCommand::EditClipText {
            clip: self.clip,
            edit,
        }))
    }
}

fn place_letters(
    text: &str,
    presentation: &TextPresentation,
    style: &TextStyle,
    frame: FrameSize,
) -> (Typeset, Vec2) {
    let (set, [left, top]) = letters_on_frame(text, presentation, style, frame);
    let middle = Vec2::new(frame.width() as f32, frame.height() as f32) / 2.0;
    (set, Vec2::new(left as f32, top as f32) - middle)
}

fn grown(area: LetterRect, by: f32) -> LetterRect {
    LetterRect {
        left: area.left - by,
        top: area.top - by,
        right: area.right + by,
        bottom: area.bottom + by,
    }
}

/// Куда нужно попасть, чтобы начать печатать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TypingPlace {
    /// Только на сами буквы: рядом под рукой что-то ещё.
    Letters,
    /// Куда угодно в кадр титра.
    WholeFrame,
}

/// Начинает набор в титре под указателем: выделен весь текст, первая буква его заменит.
/// `false` — титра там нет.
pub(super) fn start(
    ui: &Ui,
    viewport: ViewportTransform,
    state: &mut UiState,
    document: &KnownProject<'_>,
    pointer: Pos2,
    place: TypingPlace,
) -> bool {
    if state.canvas.mode() != CanvasMode::Transform || state.player.is_playing() {
        return false;
    }
    let at = document.shown_time(state.player.playhead());
    let title = |clip| Title::new(document, clip_in_sight(document, clip, at)?, at, viewport);
    let selected = document
        .sole_subject(state.selection().clips())
        .and_then(|clip| title(clip.id()));
    // Выделенный титр важнее лежащих выше, а верхние — нижних: первой в документе идёт верхняя.
    let under = selected
        .iter()
        .find(|title| title.has_letters_at(pointer))
        .is_none()
        .then(|| {
            let clips = document.tracks().iter().flat_map(|track| track.clips());
            let mut titles = clips.filter_map(|clip| title(clip.id()));
            titles.find(|title| title.has_letters_at(pointer))
        })
        .flatten();
    // Мимо букв, но в кадре выделенного титра: в пустой титр иначе было бы не попасть.
    let Some(title) = under.or(selected) else {
        return false;
    };
    let project = title.viewport.viewport_to_project(pointer);
    let is_inside =
        place == TypingPlace::WholeFrame && title.geometry.contains_project_point(project);
    if !title.has_letters_at(pointer) && !is_inside {
        return false;
    }
    state.select_clip(title.clip);
    state.title_tool.write(Writing {
        clip: title.clip,
        selection: title.set.select(0..title.text.len()),
        composing: false,
        touched: ui.input(|input| input.time),
    });
    // Набранное до первого кадра набора — уже этому титру, а не сочетаниям окна.
    take_keyboard(ui.ctx(), typing_id(ui));
    ui.ctx().request_repaint();
    true
}

/// Кому принадлежит клавиатура, пока печатают в кадре.
fn typing_id(ui: &Ui) -> Id {
    ui.make_persistent_id("preview_title_typing")
}

/// Ведёт набор и отдаёт правки. `None` — в кадре ничего не печатают.
pub(super) fn show(
    ui: &mut Ui,
    placement: &CanvasPlacement,
    viewport: ViewportTransform,
    state: &mut UiState,
    document: &KnownProject<'_>,
    config: &AppConfig,
) -> Option<Vec<EditorAction>> {
    let mut writing = *state.title_tool.writing()?;
    let at = document.shown_time(state.player.playhead());
    let title = clip_in_sight(document, writing.clip, at)
        .filter(|_| !state.player.is_playing())
        .and_then(|clip| Title::new(document, clip, at, viewport));
    // Титр ушёл из кадра, заперт или пошло воспроизведение: печатать негде.
    let Some(mut title) = title else {
        state.title_tool.finish_writing();
        return None;
    };
    let controls = placement.controls;
    let button = controls.with_min_x(controls.right() - CROP_BUTTON_WIDTH);
    if overlay_button(ui, button, "Done", "Finish typing", true, config).clicked() {
        state.title_tool.finish_writing();
        return None;
    }
    let response = ui.interact(placement.stage, typing_id(ui), Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, "Title on the frame"));
    // Буквы могли выделить, а текст — поменять и в инспекторе: курсор остаётся внутри него.
    writing.selection = match state.title_tool.selected_elsewhere() {
        Some(range) => title.set.select(range),
        None => title.set.renew(writing.selection),
    };
    let mut session = Session {
        title: &mut title,
        writing,
        now: ui.input(|input| input.time),
        actions: Vec::new(),
        goes_on: true,
    };
    let was_composing = writing.composing;
    let pointer_pressed = session.follow_pointer(ui, &response);
    if keep_focus(ui, &response) {
        session.follow_keys(ui, &response);
    }
    let Session {
        writing,
        actions,
        goes_on,
        ..
    } = session;
    if goes_on {
        state.title_tool.write(writing);
        let painter = ui.painter().with_clip_rect(placement.stage);
        let caret = draw(&painter, &title, &writing, response.has_focus(), config);
        if response.has_focus() {
            tell_input_method(ui, &title, caret, was_composing && pointer_pressed);
        }
    } else {
        state.title_tool.finish_writing();
        ui.memory_mut(|memory| memory.surrender_focus(response.id));
        ui.ctx().request_repaint();
    }
    Some(actions)
}

/// Держит клавиатуру за набором, пока её не забрало другое поле или окно поверх.
/// Возвращает, можно ли печатать.
fn keep_focus(ui: &Ui, response: &Response) -> bool {
    let is_free = ui
        .memory(|memory| memory.focused().is_none() && memory.allows_interaction(ui.layer_id()))
        && !Popup::is_any_open(ui.ctx());
    if is_free {
        response.request_focus();
    }
    let everything = EventFilter {
        tab: true,
        horizontal_arrows: true,
        vertical_arrows: true,
        escape: true,
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, everything));
    // Нажатия этого кадра ещё для того, кто держал клавиатуру до нас: Enter, которым закончили
    // ввод числа в инспекторе, иначе заменил бы выделенный текст новой строкой.
    response.has_focus() && ui.memory(|memory| memory.had_focus_last_frame(response.id))
}

/// Один кадр набора.
struct Session<'a> {
    title: &'a mut Title,
    writing: Writing,
    now: f64,
    actions: Vec<EditorAction>,
    /// Не попросили ли закончить.
    goes_on: bool,
}

impl Session<'_> {
    /// Щелчок ставит курсор, протягивание выделяет, щелчок мимо букв заканчивает набор.
    /// Возвращает, нажимали ли в этом кадре.
    fn follow_pointer(&mut self, ui: &Ui, response: &Response) -> bool {
        let Some(pointer) = response.ctx.pointer_interact_pos() else {
            return false;
        };
        let is_over = response.contains_pointer() && self.title.has_letters_at(pointer);
        if is_over {
            ui.ctx().set_cursor_icon(CursorIcon::Text);
        }
        let (pressed, extends) = ui.input(|input| {
            (
                input.pointer.primary_pressed() && response.is_pointer_button_down_on(),
                hand_modifiers(input).shift,
            )
        });
        let point = self.title.in_letters(pointer);
        let (set, selection) = (&self.title.set, self.writing.selection);
        let picked = if pressed && !is_over {
            self.goes_on = false;
            return true;
        } else if response.was_triple_clicked() {
            set.pick(point.x, point.y, Pick::Line)
        } else if response.was_double_clicked() {
            set.pick(point.x, point.y, Pick::Word)
        } else if pressed && !extends {
            set.pick(point.x, point.y, Pick::Place)
        } else if pressed || response.dragged() {
            set.stretch(selection, point.x, point.y)
        } else {
            return false;
        };
        self.move_to(picked);
        pressed
    }

    fn move_to(&mut self, selection: lettering::LetterSelection) {
        self.writing.selection = selection;
        self.writing.composing = false;
        self.writing.touched = self.now;
    }

    fn follow_keys(&mut self, ui: &Ui, response: &Response) {
        for event in ui.input(|input| input.events.clone()) {
            let Some(intent) = Intent::of(&event, self.writing.composing) else {
                continue;
            };
            self.follow(ui, response, intent);
            // После отмены текст у документа уже другой: остальное — со следующего кадра.
            if !self.goes_on || matches!(self.actions.last(), Some(EditorAction::Undo)) {
                break;
            }
        }
    }

    fn follow(&mut self, ui: &Ui, response: &Response, intent: Intent) {
        let selection = self.writing.selection;
        if let Some(moved) =
            title_keys::moved(&self.title.set, selection, &self.title.text, &intent)
        {
            self.move_to(moved);
            return;
        }
        match intent {
            Intent::Step(..) | Intent::SelectAll => {}
            Intent::Insert(text) => self.replace(selection.range(), text),
            Intent::Erase(erase) => {
                self.replace(self.title.set.erased(selection, erase), String::new());
            }
            Intent::Compose(word) => {
                let start = selection.range().start;
                let end = start + word.len();
                self.replace(selection.range(), word);
                if end > start {
                    self.writing.selection = self.title.set.select(start..end);
                    self.writing.composing = true;
                }
            }
            Intent::EraseAround { before, after } => {
                let range = title_keys::around(&self.title.text, selection, before, after);
                self.replace(range, String::new());
            }
            Intent::Copy | Intent::Cut => {
                let range = selection.range();
                let letters = self.title.text.get(range.clone()).unwrap_or_default();
                if letters.is_empty() {
                    return;
                }
                response.ctx.copy_text(letters.to_owned());
                if intent == Intent::Cut {
                    self.replace(range, String::new());
                }
            }
            Intent::Undo => self.actions.push(EditorAction::Undo),
            Intent::Redo => self.actions.push(EditorAction::Redo),
            Intent::Leave => self.goes_on = false,
        }
        ui.ctx().request_repaint();
    }

    fn replace(&mut self, range: std::ops::Range<usize>, with: String) {
        let caret = range.start + with.len();
        if let Some(edit) = title_keys::replace(range, with) {
            self.actions.extend(self.title.edit(edit));
        }
        self.move_to(self.title.set.caret_before(caret));
    }
}

/// Рисует выделение, рамку букв и курсор. Возвращает место курсора на экране.
fn draw(
    painter: &Painter,
    title: &Title,
    writing: &Writing,
    has_focus: bool,
    config: &AppConfig,
) -> Rect {
    let theme = &config.theme;
    let marked = theme.accent.gamma_multiply(SELECTION_OPACITY);
    for place in title.set.selected_places(writing.selection) {
        painter.add(Shape::convex_polygon(
            title.corners(place),
            marked,
            Stroke::NONE,
        ));
    }
    let frame = title.corners(grown(title.area(), title.letter_units(FRAME_MARGIN)));
    painter.add(Shape::closed_line(
        frame,
        Stroke::new(FRAME_WIDTH, theme.accent),
    ));
    let place = title.set.caret_place(writing.selection, 0.0);
    let ends = [
        title.on_screen(place.left, place.top),
        title.on_screen(place.left, place.bottom),
    ];
    if has_focus && writing.selection.is_empty() && caret_shines(painter, writing.touched) {
        let shade = theme.stage_bg.gamma_multiply(SHADE);
        painter.line_segment(ends, Stroke::new(CARET_WIDTH + 2.0 * SHADE_WIDTH, shade));
        painter.line_segment(ends, Stroke::new(CARET_WIDTH, theme.overlay_text));
    }
    Rect::from_two_pos(ends[0], ends[1])
}

/// Горит ли мигающий курсор сейчас; заодно просит кадр к следующей перемене.
fn caret_shines(painter: &Painter, touched: f64) -> bool {
    let context = painter.ctx();
    if !context.global_style().visuals.text_cursor.blink {
        return true;
    }
    let phase = (context.input(|input| input.time) - touched).max(0.0) / BLINK;
    let rest = (1.0 - phase.fract()) * BLINK;
    wake_after(context, Duration::from_secs_f64(rest));
    (phase as u64).is_multiple_of(2)
}

/// Говорит системе, где курсор: рядом с ним встанет окно подсказок метода ввода.
fn tell_input_method(ui: &Ui, title: &Title, caret: Rect, moved_away: bool) {
    let rect = Rect::from_points(&title.corners(title.area()));
    ui.output_mut(|output| {
        output.mutable_text_under_cursor = true;
        output.ime = Some(IMEOutput {
            purpose: IMEPurpose::Normal,
            rect,
            cursor_rect: caret,
            should_interrupt_composition: moved_away,
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::knowledge::Knowledge;
    use crate::model::{
        project::{ClipSpec, Project, TrackKind},
        time::TimeRange,
    };
    use crate::test_support::DirectEdits;

    /// Титр, повёрнутый, сдвинутый и растянутый по-разному, в уменьшенном просмотре.
    fn turned_title() -> Title {
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Text, "T1");
        let end = Time::try_from_secs_f64(4.0).unwrap();
        let range = TimeRange::new(Time::ZERO, end).unwrap();
        let id = project
            .add_clip(track, ClipSpec::text("title", "Раз\nдва", range))
            .unwrap();
        let mut style = project.clip(id).unwrap().style().clone();
        style.rotation = 30.0;
        (style.pos_x, style.pos_y) = (120.0, -80.0);
        style.uniform_scale = false;
        style.set_scale_axes(150.0, 60.0);
        project
            .set_clip_style(id, style, &Knowledge::default())
            .unwrap();
        let frame = project.settings().frame_size();
        let shown = Rect::from_min_size(Pos2::new(40.0, 70.0), Vec2::new(640.0, 360.0));
        let viewport = ViewportTransform::new(shown, frame);
        Title::new(
            &KnownProject::new(&project, &Knowledge::default()),
            project.clip(id).unwrap(),
            Time::ZERO,
            viewport,
        )
        .unwrap()
    }

    #[test]
    fn a_click_on_the_drawn_caret_returns_to_it() {
        let title = turned_title();
        for at in [0, 2, 4, 7, 9, 13] {
            let place = title.set.caret_place(title.set.caret_before(at), 0.0);
            let screen = title.on_screen(place.left, (place.top + place.bottom) / 2.0);
            let point = title.in_letters(screen);
            assert_eq!(title.set.pick(point.x, point.y, Pick::Place).caret(), at);
            assert!(title.has_letters_at(screen));
        }
        assert!(!title.has_letters_at(Pos2::new(41.0, 71.0)));
    }

    #[test]
    fn letters_turn_with_their_clip() {
        let title = turned_title();
        let line = title.on_screen(100.0, 0.0) - title.on_screen(0.0, 0.0);
        assert!((line.angle().to_degrees() - 30.0).abs() < 0.01);
        // Просмотр втрое меньше кадра, клип растянут в полтора раза.
        assert!((line.length() - 50.0).abs() < 0.01, "{}", line.length());
    }

    #[test]
    fn a_wrong_range_changes_nothing() {
        let mut title = turned_title();
        let wrong = TextEdit::Replace {
            range: 1..2,
            with: "x".into(),
        };
        assert!(title.edit(wrong).is_none());
        assert_eq!(title.text, "Раз\nдва");
    }
}
