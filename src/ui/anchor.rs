//! То, что под курсором, не уезжает, когда выше появилась или пропала строка.
//!
//! Держат это двояко. В инспекторе ([`hold_pressed`]) первый же ключ добавляет в Transform строку Motion blur: без якоря всё ниже
//! съезжало бы на её высоту, и вместо ромбика под курсором оказывалась бы корзина. Держится там только раздел, в котором человек нажал
//! сам: выбрав движение в меню поверх панели, он ждёт увидеть новую карточку, а не прежнее место.
//!
//! Человек в это время может и прокручивать: его движение и сдвиг содержимого считают порознь и складывают.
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

fn wheel_id() -> Id {
    Id::new("anchor_wheel")
}

/// Содержимое кончилось: всё, что осталось от поворота колеса, достанется самой прокрутке.
pub(in crate::ui) fn end(context: &Context) {
    let wheel = context.input(|input| input.smooth_scroll_delta().y);
    context.data_mut(|memory| memory.insert_temp(wheel_id(), wheel));
}

/// На сколько прокрутка сдвинулась от колеса в этом кадре: назад, к началу, — больше нуля. Поворот, который она взяла, egui стирает.
fn wheel_taken(context: &Context) -> f32 {
    let offered = context.data_mut(|memory| memory.remove_temp::<f32>(wheel_id()));
    let left = context.input(|input| input.smooth_scroll_delta().y);
    offered.unwrap_or_default() - left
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

/// Прокручивает содержимое вслед за разделом, на который смотрит курсор, если последним нажимали в нём. `content` — всё содержимое на экране,
/// вместе с прокрученным за край, `shown` — видимая часть панели.
pub(in crate::ui) fn hold_pressed(ui: &Ui, scroll: Id, content: Rect, shown: Rect) {
    let context = ui.ctx();
    let is_pressed_here = is_pressed_here(ui, scroll, shown);
    let pointer = context.pointer_latest_pos();
    let pointer = pointer.filter(|place| is_pressed_here && shown.contains(*place));
    let pointer = pointer.map(|place| place.y);
    let moved = shift_since_last(context, scroll, content.top(), pointer);
    let drawing = Drawing { content, shown };
    follow(context, scroll, drawing, moved, PastEnd::Cut);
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
    let drawing = Drawing { content, shown };
    let offset = follow(context, scroll, drawing, moved, PastEnd::Filled);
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
    if drawing.is_past_the_end() {
        context.request_discard("страница стала короче прокрутки");
        context.request_repaint();
    }
}

fn room(context: &Context, id: Id) -> f32 {
    let known = context.data(|memory| memory.get_temp(id));
    known.unwrap_or_default()
}

/// Запас под содержимым, которое держит [`hold_watched`]. Зовут последним внутри самого содержимого, вместо [`end`].
pub(in crate::ui) fn leave_room(ui: &mut Ui, id: Id) {
    let bottom = ui.min_rect().bottom();
    ui.expand_to_include_y(bottom + room(ui.ctx(), id));
    end(ui.ctx());
}

/// Как содержимое нарисовали в этом кадре.
#[derive(Clone, Copy)]
struct Drawing {
    content: Rect,
    shown: Rect,
}

impl Drawing {
    /// С какой прокруткой.
    fn offset(self) -> f32 {
        self.shown.top() - self.content.top()
    }

    /// Дальше прокручивать некуда.
    fn end(self) -> f32 {
        (self.content.height() - self.shown.height()).max(0.0)
    }

    /// Содержимое стало короче, чем его прокрутили.
    fn is_past_the_end(self) -> bool {
        self.offset() > self.end() + NOTICEABLE
    }

    /// Какой хотел бы прокрутку человек, если egui оставил `kept`, а колесо сдвинуло её на `wheel`. У ставшего короче содержимого egui её ещё и
    /// подрезал, а это уже не человек.
    fn wanted_by_person(self, kept: f32, wheel: f32) -> f32 {
        let is_cut = self.is_past_the_end() && kept >= self.end();
        if is_cut { self.offset() - wheel } else { kept }
    }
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

/// Что делать с прокруткой дальше конца содержимого.
#[derive(Clone, Copy)]
enum PastEnd {
    /// Не пускать. egui подрезает прокрутку уже после того, как нарисовал: кадр со слишком большой вышел бы сдвинутым вверх, а следующий вернул
    /// бы всё на место.
    Cut,
    /// Пустить: под содержимым оставят запас.
    Filled,
}

/// Двигает прокрутку вместе с содержимым и отвечает, какой она стала.
fn follow(context: &Context, scroll: Id, drawing: Drawing, moved: f32, past_end: PastEnd) -> f32 {
    let wheel = wheel_taken(context);
    let Some(mut state) = State::load(context, scroll) else {
        return 0.0;
    };
    if moved.abs() >= NOTICEABLE {
        // К тому, куда прокрутил человек, а не к тому, что помнит egui: подрезав прокрутку короткого содержимого, он уже учёл пропавшую строку, и
        // её вычли бы дважды.
        let wanted = drawing.wanted_by_person(state.offset.y, wheel);
        let held = (wanted + moved).max(0.0);
        state.offset.y = match past_end {
            PastEnd::Cut => held.min(drawing.end()),
            PastEnd::Filled => held,
        };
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
    use egui::{Event, MouseWheelUnit, Pos2, ScrollArea, TouchPhase, Vec2};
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

    /// Панель из строк, прокрученная так, что под курсором — `held`, и в последний раз нажали на ней же.
    struct Panel {
        harness: Harness<'static, Vec<String>>,
        held: &'static str,
        stood: Rect,
    }

    impl Panel {
        fn scrolled(points: f32, held: &'static str) -> Self {
            Self::of_rows(40, points, held)
        }

        fn of_rows(count: usize, points: f32, held: &'static str) -> Self {
            let rows = (0..count).map(|number| format!("row {number}")).collect();
            let harness = Harness::builder()
                .with_size(Vec2::new(200.0, 200.0))
                .build_ui_state(Self::draw, rows);
            let stood = Rect::NOTHING;
            let mut panel = Self {
                harness,
                held,
                stood,
            };
            let center = panel.harness.ctx.content_rect().center();
            panel.harness.hover_at(center);
            panel.turn_wheel(points);
            panel.harness.run_steps(30);
            let place = panel.place().center();
            panel.harness.drag_at(place);
            panel.harness.drop_at(place);
            // Отпустив, проверка убирает и курсор.
            panel.harness.hover_at(place);
            panel.harness.run_steps(30);
            panel.stood = panel.place();
            panel
        }

        fn draw(ui: &mut Ui, rows: &mut Vec<String>) {
            begin(ui.ctx());
            let area = ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |list| {
                    let top = list.cursor().top();
                    for row in rows {
                        note_heading(list.ctx(), row, list.cursor().top());
                        list.label(&*row);
                    }
                    end(list.ctx());
                    Pos2::new(list.min_rect().left(), top)
                });
            let content = Rect::from_min_size(area.inner, area.content_size);
            hold_pressed(ui, area.id, content, area.inner_rect);
        }

        fn place(&self) -> Rect {
            self.harness.get_by_label(self.held).rect()
        }

        /// На сколько строки стоят одна ниже другой.
        fn row_step(&self) -> f32 {
            let top = |row| self.harness.get_by_label(row).rect().top();
            top("row 1") - top("row 0")
        }

        /// Крутит колесо: вниз — больше нуля. Меньше восьми точек egui отдаёт сразу, в одном кадре.
        fn turn_wheel(&mut self, points: f32) {
            self.harness.event(Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -points),
                phase: TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
            });
        }

        /// На сколько строка под курсором сместилась на экране: вниз — больше нуля.
        #[track_caller]
        fn assert_moved_by(&self, points: f32) {
            let expected = self.stood.translate(Vec2::new(0.0, points));
            let place = self.place();
            assert!(
                (place.top() - expected.top()).abs() < 0.1,
                "{place:?} вместо {expected:?}"
            );
        }
    }

    const TO_THE_END: f32 = 5000.0;

    /// Панель, прокрученная до конца. Строка выше курсора пропала, содержимое стало короче, и egui подрезал прокрутку сам: строка под
    /// курсором от этого никуда не делась, хотя место под неё считают двое.
    #[test]
    fn a_row_gone_at_the_very_end_is_not_counted_twice() {
        let mut panel = Panel::scrolled(TO_THE_END, "row 38");
        panel.harness.state_mut().remove(2);
        panel.harness.step();
        panel.assert_moved_by(0.0);
    }

    /// Странице прокручиваться некуда: выше курсора появилась строка, и всё под ней просто съезжает на строку — в том же кадре, без рывка вверх.
    #[test]
    fn a_page_that_fits_is_not_scrolled_past_its_end() {
        let mut panel = Panel::of_rows(5, 0.0, "row 3");
        let step = panel.row_step();
        panel.harness.state_mut().insert(2, "came".to_owned());
        panel.harness.step();
        panel.assert_moved_by(step);
    }

    /// Колесо крутят в тот самый кадр, когда выше курсора появилась или пропала строка. Строка под курсором едет ровно на столько, на сколько
    /// прокрутили: ни чужой строки в этом сдвиге нет, ни колесо не пропало.
    #[test]
    fn the_wheel_and_a_row_that_came_are_counted_apart() {
        for points in [5.0, -5.0] {
            let mut panel = Panel::scrolled(300.0, "row 20");
            panel.harness.state_mut().insert(2, "came".to_owned());
            panel.turn_wheel(points);
            panel.harness.step();
            panel.assert_moved_by(-points);

            let mut panel = Panel::scrolled(300.0, "row 20");
            panel.harness.state_mut().remove(2);
            panel.turn_wheel(points);
            panel.harness.step();
            panel.assert_moved_by(-points);
        }
    }

    /// То же в самом конце: прокрутку egui подрезал, и сколько в ней от человека, по ней одной не узнать.
    #[test]
    fn the_wheel_is_heard_even_where_the_page_ended() {
        let mut panel = Panel::scrolled(TO_THE_END, "row 38");
        panel.harness.state_mut().remove(2);
        panel.turn_wheel(-5.0);
        panel.harness.step();
        panel.assert_moved_by(5.0);
    }
}
