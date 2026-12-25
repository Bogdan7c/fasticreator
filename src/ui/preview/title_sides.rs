//! Боковые ручки титра: они задают, где строка кончается. Буквы от них не растут — для этого есть углы.
use super::{
    path_canvas::Stage,
    shape_canvas::{Spot, show_handle, snap_point},
};
use crate::{
    editor::{EditorAction, EditorCommand, style_edit::EditMoment, text_edit::commands_for_text},
    engine::titles::letters_area,
    model::{
        clip_style::ClipStyle,
        mask::MaskVector,
        project::{Clip, LaidArea},
        text::{Overflow, TextEdit, TextParameter, TextStyle},
    },
    state::{
        UiState,
        canvas::{ProjectPoint, ShapeGrip, ShapeHold, TextEdge},
    },
};
use egui::{Pos2, Stroke, Ui};

/// У текста мельче этого на экране ручки легли бы на углы рамки, точек экрана.
const ROOM_FOR_SIDES: f32 = 24.0;
/// Уже одной точки проекта строка не бывает.
const LEAST_WIDTH: f32 = 1.0;

/// Показывает ручки и отдаёт правки. Во время показа их нет: они закрывали бы картинку.
pub(super) fn show(ui: &mut Ui, stage: &Stage<'_>, state: &mut UiState) -> Vec<EditorAction> {
    let mut actions = Vec::new();
    let Some(column) = Column::of(stage, stage.clip) else {
        return actions;
    };
    if state.player.is_playing() {
        return actions;
    }
    let shown = stage.clip.shown_style_at(stage.at, stage.sights);
    let screen = |place| on_screen(stage, &shown, place);
    let [top, bottom] = [-0.5, 0.5].map(|down| screen(column.at(0.0, down)));
    if top.distance(bottom) < ROOM_FOR_SIDES {
        return actions;
    }
    for edge in [TextEdge::Left, TextEdge::Right] {
        // Край, за который текст держится, стоит на месте: тянуть его некуда.
        if column.share_beyond(edge) <= 0.0 {
            continue;
        }
        let spot = Spot::exact(screen(column.at(edge.share(), 0.0)));
        let hold = ShapeHold::TextEdge(edge);
        if show_handle(ui, stage, spot, hold, state, &mut actions) {
            drag(ui, stage, state, &mut actions);
        }
    }
    actions
}

fn on_screen(stage: &Stage<'_>, shown: &ClipStyle, place: MaskVector) -> Pos2 {
    let MaskVector { x, y } = shown.on_frame(place);
    stage.viewport.project_to_viewport(ProjectPoint { x, y })
}

/// Кадр протяжки: титр, каким он был при нажатии, и строка до руки.
fn drag(ui: &Ui, stage: &Stage<'_>, state: &UiState, actions: &mut Vec<EditorAction>) {
    let Some(ShapeGrip {
        clip,
        hold: ShapeHold::TextEdge(edge),
        offset,
    }) = state.canvas.shape_grip()
    else {
        return;
    };
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let (Some(pointer), Some(column)) = (pointer, Column::of(stage, clip)) else {
        return;
    };
    let shown = clip.shown_style_at(stage.at, stage.sights);
    let ProjectPoint { x, y } = stage.viewport.viewport_to_project(pointer);
    let mut hand = MaskVector::new(x, y).plus(*offset);
    if shown.rotation % 360.0 == 0.0 {
        hand = hand.plus(snap_point(ui, stage, state, hand, [true, false]));
    }
    let width = column.width_under(*edge, shown.untouched(hand).x);
    show_column(stage, &shown, &column, width);
    let moment = EditMoment::new(stage.document, stage.at);
    let longest = width / stage.document.settings().frame_size().width() as f32 * 100.0;
    let mut commands = commands_for_text(clip, moment, &[(TextParameter::Longest, longest)]);
    // Строке без предела его только что поставили рукой.
    if column.style.room.overflow == Overflow::Free {
        let (clip, edit) = (clip.id(), TextEdit::Overflow(Overflow::Wrap));
        commands.push(EditorCommand::EditClipText { clip, edit });
    }
    actions.push(match commands.len() {
        0 => EditorAction::PreviewNothing,
        _ => EditorAction::Preview(EditorCommand::Group(commands)),
    });
}

/// Две черты по краям строки: буквы до них доходят не всегда.
fn show_column(stage: &Stage<'_>, shown: &ClipStyle, column: &Column, width: f32) {
    let stroke = Stroke::new(1.0, stage.config.theme.accent);
    for edge in [TextEdge::Left, TextEdge::Right] {
        let away = (edge.share() + 0.5 - column.held) * width;
        let line = [-0.5, 0.5].map(|down| {
            let y = column.at(0.0, down).y;
            on_screen(stage, shown, MaskVector::new(column.anchor() + away, y))
        });
        stage.painter.line_segment(line, stroke);
    }
}

/// Буквы титра и точка, за которую он держится.
struct Column {
    area: LaidArea,
    /// Доля ширины от левого края.
    held: f32,
    style: TextStyle,
}

impl Column {
    fn of(stage: &Stage<'_>, clip: &Clip) -> Option<Self> {
        let style = clip
            .text_presentation()?
            .style_at(clip.local_time(stage.at));
        let area = letters_area(clip, stage.at, stage.document.settings().frame_size())?;
        let [held, _] = style.held_spot().share();
        Some(Self { area, held, style })
    }

    /// Точка на рамке букв: доли от её середины.
    fn at(&self, across: f32, down: f32) -> MaskVector {
        let aside = MaskVector::new(self.area.size.x * across, self.area.size.y * down);
        self.area.center.plus(aside)
    }

    /// Неподвижная точка строки.
    fn anchor(&self) -> f32 {
        self.at(self.held - 0.5, 0.0).x
    }

    /// Какая часть строки лежит между неподвижной точкой и этим краем.
    fn share_beyond(&self, edge: TextEdge) -> f32 {
        match edge {
            TextEdge::Left => self.held,
            TextEdge::Right => 1.0 - self.held,
        }
    }

    /// Ширина строки, край которой стоит под рукой.
    fn width_under(&self, edge: TextEdge, hand: f32) -> f32 {
        let away = (hand - self.anchor()) * edge.share().signum();
        (away / self.share_beyond(edge)).max(LEAST_WIDTH)
    }
}
