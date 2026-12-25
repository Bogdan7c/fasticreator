//! Раздел под курсором не уезжает, когда выше появилась или пропала строка.
//!
//! Первый же ключ добавляет в Transform строку Motion blur. Без якоря всё ниже съезжало бы на её высоту,
//! и вместо ромбика под курсором оказывалась бы корзина.
//!
//! Держится только раздел, в котором человек нажал сам. Выбрав движение в меню поверх панели, он ждёт
//! увидеть новую карточку, а не прежнее место.
use egui::{Context, Id, Rect, Ui, containers::scroll_area::State};

/// Меньшая разница — округление раскладки, а не новая строка.
const NOTICEABLE: f32 = 0.5;

/// Заголовок раздела и его место от начала содержимого.
#[derive(Clone, Debug, PartialEq)]
struct Heading {
    title: String,
    top: f32,
}

/// Заголовки, нарисованные в этом кадре, сверху вниз; пока — на экране.
fn drawn_id() -> Id {
    Id::new("inspector_headings_drawn")
}

/// Заголовок раздела встал на экране в `top`.
pub(super) fn note_heading(context: &Context, title: &str, top: f32) {
    let heading = Heading {
        title: title.to_owned(),
        top,
    };
    context.data_mut(|memory| {
        memory
            .get_temp_mut_or_default::<Vec<Heading>>(drawn_id())
            .push(heading);
    });
}

/// Начинает новый кадр: заголовки прошлого больше не считаются.
pub(super) fn begin(context: &Context) {
    context.data_mut(|memory| memory.remove::<Vec<Heading>>(drawn_id()));
}

/// Нажимали ли в последний раз в самой панели, а не в меню поверх неё и не в другом месте окна.
fn is_pressed_here(ui: &Ui, scroll: Id, shown: Rect) -> bool {
    let context = ui.ctx();
    let id = scroll.with("pressed_here");
    if let Some(place) = context.input(|input| {
        let pointer = &input.pointer;
        pointer.primary_pressed().then(|| pointer.interact_pos())?
    }) {
        let is_here = shown.contains(place) && context.layer_id_at(place) == Some(ui.layer_id());
        context.data_mut(|memory| memory.insert_temp(id, is_here));
    }
    context.data(|memory| memory.get_temp(id)).unwrap_or(false)
}

/// Прокручивает содержимое вслед за разделом, на который смотрит курсор. `content_top` — где на экране
/// начинается содержимое, `shown` — видимая часть панели.
pub(super) fn hold(ui: &Ui, scroll: Id, content_top: f32, shown: Rect) {
    let context = ui.ctx();
    let is_pressed_here = is_pressed_here(ui, scroll, shown);
    let drawn = context.data_mut(|memory| memory.remove_temp::<Vec<Heading>>(drawn_id()));
    let mut now = drawn.unwrap_or_default();
    now.iter_mut()
        .for_each(|heading| heading.top -= content_top);
    let memory_id = scroll.with("headings");
    let before = context.data_mut(|memory| {
        let before = memory.get_temp::<Vec<Heading>>(memory_id);
        memory.insert_temp(memory_id, now.clone());
        before
    });
    let pointer = context.pointer_latest_pos();
    let pointer = pointer.filter(|place| is_pressed_here && shown.contains(*place));
    let Some((before, pointer)) = before.zip(pointer) else {
        return;
    };
    let moved = shift_under(&before, &now, pointer.y - content_top);
    if moved.abs() < NOTICEABLE {
        return;
    }
    if let Some(mut state) = State::load(context, scroll) {
        state.offset.y = (state.offset.y + moved).max(0.0);
        state.store(context, scroll);
        // Кадр, где всё съехало, человек не видит: он рисуется заново с новой прокруткой. Если egui уже
        // перерисовывал его по другой причине, новая прокрутка видна со следующего кадра.
        context.request_discard("раздел инспектора остаётся под курсором");
        context.request_repaint();
    }
}

/// На сколько сместился раздел, в котором стоял курсор: `pointer` — его место от начала содержимого.
/// Ноль — не сместился, или его больше нет.
fn shift_under(before: &[Heading], now: &[Heading], pointer: f32) -> f32 {
    let Some(held) = before.iter().rposition(|heading| heading.top <= pointer) else {
        return 0.0;
    };
    let title = &before[held].title;
    // Одинаковых названий бывает несколько: сверяем по счёту.
    let same = |headings: &[Heading]| {
        let same = headings.iter().filter(|heading| heading.title == *title);
        same.count()
    };
    let turn = same(&before[..held]);
    let mut candidates = now.iter().filter(|heading| heading.title == *title);
    if same(before) != same(now) {
        return 0.0;
    }
    let after = candidates.nth(turn);
    after.map_or(0.0, |heading| heading.top - before[held].top)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headings(places: &[(&str, f32)]) -> Vec<Heading> {
        let heading = |(title, top): &(&str, f32)| Heading {
            title: (*title).to_owned(),
            top: *top,
        };
        places.iter().map(heading).collect()
    }

    #[test]
    fn only_the_section_under_the_pointer_counts() {
        let before = headings(&[("Transform", 0.0), ("Masks", 100.0), ("Pins", 140.0)]);
        let now = headings(&[("Transform", 0.0), ("Masks", 129.0), ("Pins", 169.0)]);
        assert_eq!(shift_under(&before, &now, 150.0), 29.0);
        assert_eq!(shift_under(&before, &now, 50.0), 0.0);
        assert_eq!(shift_under(&before, &now, -5.0), 0.0);
    }

    #[test]
    fn a_vanished_section_holds_nothing() {
        let before = headings(&[("Fill", 0.0), ("Fill", 50.0), ("Pins", 90.0)]);
        let now = headings(&[("Fill", 0.0), ("Fill", 60.0)]);
        assert_eq!(shift_under(&before, &now, 95.0), 0.0);
        assert_eq!(shift_under(&before, &now, 55.0), 10.0);
        assert_eq!(
            shift_under(&before, &headings(&[("Fill", 60.0)]), 55.0),
            0.0
        );
    }
}
