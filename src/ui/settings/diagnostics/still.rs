//! Пока человек занят делом, страница показывает то, на чём он за него взялся.
//!
//! Новость, пришедшая посреди нажатия или выбора из раскрытого списка, сдвинула бы строки у него под рукой. Она никуда не денется и
//! появится, как только он отпустит кнопку или закроет список.
use super::DiagnosticsView;
use egui::{Context, Event, Id, Popup};
use std::sync::Arc;

/// Показанное в последнем кадре.
#[derive(Clone)]
struct Shown {
    frame: u64,
    view: Arc<DiagnosticsView>,
}

/// Что показать в этом кадре: свежее или прежнее. Зовут каждый кадр, пока страница открыта.
pub(super) fn view_to_show(context: &Context, fresh: &DiagnosticsView) -> Arc<DiagnosticsView> {
    let id = Id::new("diagnostics_shown");
    let frame = context.cumulative_frame_nr();
    let former = context.data(|memory| memory.get_temp::<Shown>(id));
    // Спрашивают и тогда, когда ответ не нужен: иначе нажатия этого кадра остались бы незамеченными.
    let is_hand_busy = is_hand_busy(context);
    let former = former.filter(|former| {
        // Кадр egui рисует и дважды: оба раза в нём одно и то же, хотя о нажатии во второй раз уже не слышно.
        let is_same_frame = former.frame == frame;
        // А вид, который был на странице до того, как её закрыли, давно устарел.
        let is_last_frame = former.frame + 1 == frame;
        is_same_frame || is_last_frame && is_hand_busy
    });
    let view = former.map_or_else(|| Arc::new(fresh.clone()), |former| former.view);
    let shown = Shown {
        frame,
        view: view.clone(),
    };
    context.data_mut(|memory| memory.insert_temp(id, shown));
    view
}

/// Держит кнопку, тянет ручку, только что отпустил — или выбирает из раскрытого списка.
fn is_hand_busy(context: &Context) -> bool {
    let is_released = context.input(|input| input.pointer.any_released());
    is_holding(context) || is_released || Popup::is_any_open(context)
}

/// Держит ли страницу нажатие. Одному [`any_down`](egui::PointerState::any_down) верить нельзя: отменённое касание и нажатие, ушедшее вместе с
/// курсором или вниманием в другое окно, отпускания не присылают, и кнопка у egui осталась бы нажатой до следующего щелчка. Поэтому
/// удержание начинает нажатие, а кончает всё, после чего отпускания можно и не дождаться. Начать его заново может только новое нажатие.
fn is_holding(context: &Context) -> bool {
    let id = Id::new("diagnostics_held");
    let held = context.data(|memory| memory.get_temp(id));
    let held = context.input(|input| {
        let after = |held, event: &Event| match event {
            Event::PointerButton { pressed: true, .. } => true,
            Event::PointerGone | Event::WindowFocused(false) => false,
            _ => held,
        };
        let held = input.events.iter().fold(held.unwrap_or(false), after);
        held && input.pointer.any_down()
    });
    context.data_mut(|memory| memory.insert_temp(id, held));
    held
}
