//! То, что под курсором, не уезжает, когда выше появилась или пропала строка.
//!
//! Держат это двояко. В инспекторе ([`hold_pressed`]) первый же ключ добавляет в Transform строку Motion blur: без якоря всё ниже
//! съезжало бы на её высоту, и вместо ромбика под курсором оказывалась бы корзина. Держится там только раздел, в котором человек нажал
//! сам: выбрав движение в меню поверх панели, он ждёт увидеть новую карточку, а не прежнее место.
//!
//! А есть страницы, где строки приходят сами ([`hold_watched`]): человек целится в ручку, а под рукой уже другая. Там держится то, на
//! что он смотрит, нажимал он или ещё нет.
use egui::{Context, Id, Rect, Ui, containers::scroll_area::State};

/// Меньшая разница — округление раскладки, а не новая строка.
const NOTICEABLE: f32 = 0.5;

/// Заголовок раздела или строка и её место от начала содержимого.
#[derive(Clone, Debug, PartialEq)]
struct Heading {
    title: String,
    top: f32,
}

/// Заголовки, нарисованные в этом кадре, сверху вниз; пока — на экране. `None` — места здесь никто не держит.
type Drawn = Option<Vec<Heading>>;

fn drawn_id() -> Id {
    Id::new("anchor_headings_drawn")
}

/// Раздел или строка с таким именем встали на экране в `top`. Там, где место никто не держит, это ничего не стоит.
pub(in crate::ui) fn note_heading(context: &Context, title: &str, top: f32) {
    context.data_mut(|memory| {
        if let Some(drawn) = memory.get_temp_mut_or_default::<Drawn>(drawn_id()) {
            drawn.push(Heading {
                title: title.to_owned(),
                top,
            });
        }
    });
}

/// С этого места строки прокручиваемого содержимого считают, пока его не удержат.
pub(in crate::ui) fn begin(context: &Context) {
    context.data_mut(|memory| memory.insert_temp::<Drawn>(drawn_id(), Some(Vec::new())));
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

/// Прокручивает содержимое вслед за разделом, на который смотрит курсор, если последним нажимали в нём. `content_top` — где на экране
/// начинается содержимое, `shown` — видимая часть панели.
pub(in crate::ui) fn hold_pressed(ui: &Ui, scroll: Id, content_top: f32, shown: Rect) {
    let context = ui.ctx();
    let is_pressed_here = is_pressed_here(ui, scroll, shown);
    let pointer = context.pointer_latest_pos();
    let pointer = pointer.filter(|place| is_pressed_here && shown.contains(*place));
    let moved = shift_since_last(context, scroll, content_top, pointer.map(|place| place.y));
    follow(context, scroll, shown.top() - content_top, moved);
}

/// Прокручиваемое содержимое, строки в которое приходят сами.
pub(in crate::ui) struct Watched {
    pub scroll: Id,
    /// Под этим именем помнят [запас](leave_room) под содержимым.
    pub room: Id,
    /// Всё содержимое на экране, вместе с запасом и тем, что прокрутили за край.
    pub content: Rect,
    /// Место, отведённое под него в окне.
    pub shown: Rect,
}

/// Прокручивает содержимое вслед за тем, на что человек смотрит: это строка под курсором, а когда курсор не здесь — верхняя видимая.
pub(in crate::ui) fn hold_watched(ui: &Ui, watched: &Watched) {
    let context = ui.ctx();
    let Watched {
        scroll,
        room: room_id,
        content,
        shown,
    } = *watched;
    let pointer = context.pointer_latest_pos();
    let pointer = pointer.filter(|place| shown.contains(*place));
    let watched = pointer.map_or(shown.top(), |place| place.y);
    let moved = shift_since_last(context, scroll, content.top(), Some(watched));
    let drawn = shown.top() - content.top();
    let offset = follow(context, scroll, drawn, moved);
    // Короткой странице прокручиваться некуда: место под последней строкой оставляют ровно на столько, сколько не хватило.
    let room = room(context, room_id);
    let lacking = offset + shown.height() - (content.height() - room);
    let is_shifted = moved.abs() >= NOTICEABLE;
    let room = if is_shifted {
        lacking
    } else {
        // Человек прокрутил назад или страница выросла — запас больше не нужен.
        lacking.min(room)
    };
    context.data_mut(|memory| memory.insert_temp(room_id, room.max(0.0)));
    // Страница сама стала короче, и её нарисовали дальше конца: egui вернёт её только в следующем кадре, и всё прыгнет ещё раз.
    let end = (content.height() - shown.height()).max(0.0);
    if drawn > end + NOTICEABLE {
        context.request_discard("страница стала короче прокрутки");
        context.request_repaint();
    }
}

fn room(context: &Context, id: Id) -> f32 {
    let known = context.data(|memory| memory.get_temp(id));
    known.unwrap_or_default()
}

/// Запас под содержимым, которое держит [`hold_watched`]. Зовут последним внутри самого содержимого.
pub(in crate::ui) fn leave_room(ui: &mut Ui, id: Id) {
    let bottom = ui.min_rect().bottom();
    ui.expand_to_include_y(bottom + room(ui.ctx(), id));
}

/// На сколько с прошлого кадра сместилось то, что было на высоте `watched`. Нарисованное сейчас запоминает для следующего.
fn shift_since_last(context: &Context, scroll: Id, content_top: f32, watched: Option<f32>) -> f32 {
    let memory_id = scroll.with("headings");
    let (before, now) = context.data_mut(|memory| {
        let drawn = memory.get_temp_mut_or_default::<Drawn>(drawn_id());
        let mut now = drawn.take().unwrap_or_default();
        now.iter_mut()
            .for_each(|heading| heading.top -= content_top);
        let before = memory.get_temp::<Vec<Heading>>(memory_id);
        memory.insert_temp(memory_id, now.clone());
        (before, now)
    });
    let known = before.zip(watched);
    known.map_or(0.0, |(before, watched)| {
        shift_under(&before, &now, watched - content_top)
    })
}

/// Двигает прокрутку вместе с содержимым и отвечает, какой она стала. `drawn` — прокрутка, с которой содержимое нарисовано в этом кадре.
fn follow(context: &Context, scroll: Id, drawn: f32, moved: f32) -> f32 {
    let Some(mut state) = State::load(context, scroll) else {
        return 0.0;
    };
    if moved.abs() >= NOTICEABLE {
        // Считают от нарисованного, а не от того, что помнит egui: содержимое стало короче — и прокрутку он уже подрезал сам. Прибавить к
        // подрезанной значило бы сдвинуть всё дважды.
        state.offset.y = (drawn + moved).max(0.0);
        state.store(context, scroll);
        // Кадр, где всё съехало, человек не видит: он рисуется заново с новой прокруткой. Если egui уже
        // перерисовывал его по другой причине, новая прокрутка видна со следующего кадра.
        context.request_discard("то, что под курсором, остаётся на месте");
        context.request_repaint();
    }
    state.offset.y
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
    use egui::{Event, MouseWheelUnit, ScrollArea, TouchPhase, Vec2};
    use egui_kittest::{Harness, kittest::Queryable as _};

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

    /// Панель, прокрученная до конца. Строка выше курсора пропала, содержимое стало короче, и egui подрезал прокрутку сам: строка под
    /// курсором от этого никуда не делась, хотя место под неё считают двое.
    #[test]
    fn a_row_gone_at_the_very_end_is_not_counted_twice() {
        let draw = |ui: &mut Ui, rows: &mut Vec<String>| {
            begin(ui.ctx());
            let area = ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |list| {
                    let top = list.cursor().top();
                    for row in rows {
                        note_heading(list.ctx(), row, list.cursor().top());
                        list.label(&*row);
                    }
                    top
                });
            hold_pressed(ui, area.id, area.inner, area.inner_rect);
        };
        let rows = (0..40).map(|number| format!("row {number}")).collect();
        let mut harness = Harness::builder()
            .with_size(Vec2::new(200.0, 200.0))
            .build_ui_state(draw, rows);
        let held = |harness: &Harness<'_, Vec<String>>| harness.get_by_label("row 38").rect();
        harness.hover_at(harness.ctx.content_rect().center());
        harness.event(Event::MouseWheel {
            unit: MouseWheelUnit::Page,
            delta: Vec2::new(0.0, -100.0),
            phase: TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(30);
        let place = held(&harness).center();
        harness.drag_at(place);
        harness.drop_at(place);
        // Отпустив, проверка убирает и курсор.
        harness.hover_at(place);
        harness.run_steps(30);
        let stood = held(&harness);
        harness.state_mut().remove(2);
        harness.step();
        assert_eq!(held(&harness), stood);
    }
}
