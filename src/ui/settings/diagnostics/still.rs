//! Пока человек занят делом, страница показывает то, на чём он за него взялся.
//!
//! Новость, пришедшая посреди нажатия или выбора из раскрытого списка, сдвинула бы строки у него под рукой. Она никуда не денется и
//! появится, как только он отпустит кнопку или закроет список.
use super::DiagnosticsView;
use egui::{Context, Event, Id, PointerButton, Popup};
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

/// Какими кнопками держат страницу.
#[derive(Clone, Default)]
struct Held {
    frame: u64,
    buttons: Vec<PointerButton>,
}

/// Держит ли страницу нажатие. Помнят, какая кнопка её держит: у [`any_down`](egui::PointerState::any_down) об этом не спросить. Отменённое
/// касание и нажатие, ушедшее вместе с курсором или вниманием в другое окно, отпускания не присылают, и такая кнопка у egui осталась бы
/// нажатой до следующего щелчка ею же. Поэтому уход курсора и потеря внимания забывают все кнопки сразу, а отпущенная другая старой не
/// возвращает.
fn is_holding(context: &Context) -> bool {
    let id = Id::new("diagnostics_held");
    let frame = context.cumulative_frame_nr();
    let former = context.data(|memory| memory.get_temp::<Held>(id));
    // Пока страница закрыта, событий она не видит, и о прежних нажатиях судить нечем.
    let former = former.filter(|held| frame.saturating_sub(held.frame) <= 1);
    let mut buttons = former.map(|held| held.buttons).unwrap_or_default();
    context.input(|input| {
        for event in &input.events {
            match event {
                Event::PointerButton {
                    button, pressed, ..
                } => {
                    buttons.retain(|held| held != button);
                    buttons.extend(pressed.then_some(*button));
                }
                Event::PointerGone | Event::WindowFocused(false) => buttons.clear(),
                _ => {}
            }
        }
    });
    let is_holding = !buttons.is_empty();
    context.data_mut(|memory| memory.insert_temp(id, Held { frame, buttons }));
    is_holding
}
