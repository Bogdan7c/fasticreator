//! Пока человек занят делом, страница показывает то, на чём он за него взялся.
//!
//! Новость, пришедшая посреди нажатия или выбора из раскрытого списка, сдвинула бы строки у него под рукой. Она никуда не денется и
//! появится, как только он отпустит кнопку или закроет список.
use super::DiagnosticsView;
use egui::{Context, Id, Popup};
use std::sync::Arc;

/// Показанное в последнем кадре.
#[derive(Clone)]
struct Shown {
    frame: u64,
    view: Arc<DiagnosticsView>,
}

/// Что показать в этом кадре: свежее или прежнее.
pub(super) fn view_to_show(context: &Context, fresh: &DiagnosticsView) -> Arc<DiagnosticsView> {
    let id = Id::new("diagnostics_shown");
    let frame = context.cumulative_frame_nr();
    let former = context.data(|memory| memory.get_temp::<Shown>(id));
    let former = former.filter(|former| {
        // Кадр egui рисует и дважды: оба раза в нём одно и то же, хотя о нажатии во второй раз уже не слышно.
        let is_same_frame = former.frame == frame;
        // А вид, который был на странице до того, как её закрыли, давно устарел.
        let is_last_frame = former.frame + 1 == frame;
        is_same_frame || is_last_frame && is_hand_busy(context)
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
    let is_pressing =
        context.input(|input| input.pointer.any_down() || input.pointer.any_released());
    is_pressing || Popup::is_any_open(context)
}
