//! Беда приходит, когда хочет, а рука человека уже на ручке: то, на что он смотрит, под ней и остаётся.
use super::*;
use crate::ui::settings::diagnostics::DiagnosticsAction;
use egui::{Event, MouseWheelUnit, PointerButton, Pos2, Rect, TouchPhase, Vec2};

const STILL_RECORDING: &str = "Still recording what happens next";

/// Беду дописывают заметное время: и до конца, и после него окно успевает нарисовать не один кадр.
fn slowly_finished() -> BlackBoxSettings {
    quick(|own| own.triggers.after = Duration::from_millis(300))
}

/// Поворот колеса: вниз — больше нуля. Меньше восьми точек egui отдаёт сразу, в одном кадре.
fn wheel(points: f32) -> Event {
    Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: Vec2::new(0.0, -points),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
    }
}

/// Страница с раскрытыми признаками беды.
fn open_problems(bench: &mut Bench) {
    bench.open_page();
    open_settings(&mut bench.window);
    press(&mut bench.window, "Problems and kept moments");
}

impl Bench {
    fn rect_of(&self, role: Role, label: &str) -> Rect {
        let harness = &self.window.harness;
        harness.get_by_role_and_label(role, label).rect()
    }

    /// Прокручивает страницу до ручки и ставит на неё курсор. Отвечает, где он.
    fn point_at(&mut self, role: Role, label: &str) -> Pos2 {
        let harness = &self.window.harness;
        harness.get_by_role_and_label(role, label).scroll_to_me();
        self.window.settle();
        let place = self.rect_of(role, label).center();
        self.window.harness.hover_at(place);
        self.window.settle();
        place
    }

    /// Щелчок туда, где уже стоит курсор, что бы под ним ни оказалось.
    fn click_there(&mut self, place: Pos2) {
        self.window.harness.drag_at(place);
        self.window.harness.drop_at(place);
        self.window.settle();
    }

    /// Нажимает и держит. Беда после этого не должна сдвинуть ничего.
    fn press_there(&mut self, place: Pos2, button: PointerButton) {
        self.turn_button(place, button, true /* pressed */);
    }

    fn release_there(&mut self, place: Pos2, button: PointerButton) {
        self.turn_button(place, button, false /* pressed */);
    }

    fn turn_button(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
        self.window.harness.event(Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
        self.window.harness.step();
    }

    fn fail_a_frame(&self) {
        let mut failed = self.writer.event(&engine::FAILED);
        failed.value(Value::code(6)).send();
    }

    fn lose_the_card(&self) {
        let mut lost = self.writer.event(&engine::CARD_LOST);
        lost.value(Value::code(1)).send();
    }

    /// Ждёт, пока чёрный ящик узнает о стольких бедах, и показывает ещё несколько кадров.
    fn wait_for_troubles(&mut self, count: usize) {
        self.wait("беда у чёрного ящика", |window| {
            incidents(window.app()).len() == count
        });
        self.window.settle();
    }

    /// То же, но не рисуя ни кадра: пока окно стоит, время в нём не идёт.
    fn wait_without_frames(&mut self) {
        let deadline = Instant::now() + PATIENCE;
        while self.incidents().is_empty() {
            assert!(Instant::now() < deadline, "чёрный ящик не узнал о беде");
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn run_out_of_memory(&self) {
        self.writer.event(&gpu::journal::EXHAUSTED).send();
    }

    /// Крутит колесо над курсором: вниз — больше нуля.
    fn turn_wheel(&mut self, points: f32) {
        self.window.harness.event(wheel(points));
        for _ in 0..4 {
            self.window.settle();
        }
    }

    fn cards(&self) -> usize {
        cards(&self.window)
    }
}

/// Сколько бед в списке.
fn cards(window: &Window) -> usize {
    let cards = window.harness.query_all_by_label_contains("Save report…");
    cards.count()
}

/// Ни в одном кадре, пока на страницу приходит беда, ручка не сходит с места, и щелчок меняет именно её.
#[test]
fn a_trouble_that_comes_leaves_the_setting_under_the_cursor() {
    let mut bench = Bench::new(quick(|_| {}));
    open_problems(&mut bench);
    let (role, label) = (Role::CheckBox, "A device is lost");
    let place = bench.point_at(role, label);
    let stood = bench.rect_of(role, label);
    // Первая карточка встаёт вместо слов «ничего не случилось», вторая добавляется к ней.
    for (count, happen) in [
        (1, Bench::fail_a_frame as fn(&Bench)),
        (2, Bench::lose_the_card),
    ] {
        happen(&bench);
        bench.wait("карточка беды", |window| {
            let own = window.harness.get_by_role_and_label(role, label);
            assert_eq!(own.rect(), stood, "ручка уехала из-под курсора");
            cards(window) == count
        });
        bench.window.settle();
        assert_eq!(bench.rect_of(role, label), stood);
    }
    let before = bench.window.app().workspace().settings().black_box.clone();
    assert!(before.triggers.device_lost.enabled);
    bench.click_there(place);
    let mut after = bench.window.app().workspace().settings().black_box.clone();
    assert!(
        !after.triggers.device_lost.enabled,
        "щелчок достался другому"
    );
    after.triggers.device_lost.enabled = true;
    assert_eq!(
        after, before,
        "кроме ручки под курсором, ничего не сменилось"
    );
}

/// Человек крутит колесо в тот самый кадр, когда выше курсора встаёт карточка беды. Страница едет ровно на столько, на сколько он прокрутил.
#[test]
fn a_trouble_does_not_eat_the_wheel() {
    for points in [5.0, -5.0] {
        let mut bench = Bench::new(quick(|_| {}));
        open_problems(&mut bench);
        let (role, label) = (Role::CheckBox, "A device is lost");
        bench.point_at(role, label);
        let stood = bench.rect_of(role, label);
        bench.fail_a_frame();
        bench.wait_without_frames();
        bench.window.harness.event(wheel(points));
        bench.window.harness.step();
        assert_eq!(bench.cards(), 1, "карточка встала в этом же кадре");
        let moved = bench.rect_of(role, label).top() - stood.top();
        assert!((moved + points).abs() < 0.1, "{moved} вместо {}", -points);
    }
}

/// Короткой странице прокручиваться некуда, но и на ней первая беда не подсовывает под курсор свои кнопки.
#[test]
fn a_short_page_stands_still_too() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    let (role, label) = (Role::Button, "Recording settings");
    bench.point_at(role, label);
    let stood = bench.rect_of(role, label);
    bench.fail_a_frame();
    // Карточку ждут дописанной: до того в ней на строку больше.
    bench.wait("карточка беды", |window| {
        let ready = window.harness.query_by_label("Save report…");
        ready.is_some()
    });
    bench.window.settle();
    assert_eq!(bench.rect_of(role, label), stood);

    // Ради этого страницу прокрутили дальше её конца. Человек вернулся наверх — и пустого места внизу больше нет.
    let first = (Role::CheckBox, "Remember what happened");
    let scrolled = bench.rect_of(first.0, first.1).top();
    bench.turn_wheel(-300.0);
    let returned = bench.rect_of(first.0, first.1).top();
    assert!(returned > scrolled + 30.0, "{scrolled} -> {returned}");
    bench.turn_wheel(300.0);
    assert_eq!(bench.rect_of(first.0, first.1).top(), returned);

    let place = bench.point_at(role, label);
    bench.lose_the_card();
    bench.wait_for_troubles(2);
    bench.click_there(place);
    assert!(shows(&mut bench.window, "Part by part"), "раздел раскрылся");
}

/// Беду ещё дописывают, и в карточке об этом строка. Дописали — строка ушла, карточка стала ниже, и страница вместе с ней. Ручка под
/// курсором не сдвинулась ни в одном кадре, а кнопка отчёта всё это время стоит в карточке: выключена, говорит почему, но не пропадает.
#[test]
fn a_finished_card_leaves_the_setting_under_the_cursor() {
    let mut bench = Bench::new(slowly_finished());
    bench.open_page();
    let (role, label) = (Role::Button, "Recording settings");
    bench.point_at(role, label);
    let stood = bench.rect_of(role, label);
    bench.fail_a_frame();
    bench.wait_for_words(STILL_RECORDING);
    bench.wait("дописали", |window| {
        let own = window.harness.get_by_role_and_label(role, label);
        assert_eq!(own.rect(), stood, "ручка уехала из-под курсора");
        assert_eq!(cards(window), 1, "кнопка отчёта пропала");
        !shows(window, STILL_RECORDING)
    });
    bench.window.settle();
    assert_eq!(bench.rect_of(role, label), stood);
}

/// Человек уже навёл курсор на кнопку отчёта и ждёт, когда она включится. Включилась она там же, где стояла.
#[test]
fn the_report_button_is_enabled_where_it_waited() {
    let mut bench = Bench::new(slowly_finished());
    bench.open_page();
    bench.fail_a_frame();
    bench.wait_for_words(STILL_RECORDING);
    let button = |window: &Window| {
        let harness = &window.harness;
        harness.get_by_label_contains("Save report…").rect()
    };
    let stood = button(&bench.window);
    bench.window.harness.hover_at(stood.center());
    bench.wait("дописали", |window| {
        assert_eq!(button(window), stood, "кнопка ушла из-под руки");
        window.harness.query_by_label("Save report…").is_some()
    });
    bench.click_there(stood.center());
    bench.wait_for_words("What goes into the report");
}

/// Курсор в стороне, а страницу прокрутили до настроек: стоит то, что видно сверху.
#[test]
fn a_page_scrolled_to_its_settings_stands_still_without_a_cursor() {
    let mut bench = Bench::new(quick(|_| {}));
    open_problems(&mut bench);
    let (role, label) = (Role::CheckBox, "A device is lost");
    bench.point_at(role, label);
    bench.turn_wheel(200.0);
    bench.window.harness.hover_at(Pos2::new(1.0, 1.0));
    bench.window.settle();
    let stood = bench.rect_of(role, label);
    bench.fail_a_frame();
    bench.wait("карточка беды", |window| cards(window) == 1);
    assert_eq!(bench.rect_of(role, label), stood);
}

/// Состав отчёта ушёл с прокрученной страницы, когда программа закончила. Страница стала короче, и встаёт она сразу: второго прыжка, при
/// котором щелчок ушёл бы мимо, нет.
#[test]
fn a_page_that_became_shorter_settles_in_one_frame() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    bench.fail_a_frame();
    bench.wait_for_words("Save report…");
    let ready = |window: &mut Window| {
        let button = window.harness.query_by_label("Save report…");
        button.is_some()
    };
    bench.wait("происшествие дописано", ready);
    press(&mut bench.window, "Save report…");
    bench.wait_for_words("What goes into the report");
    // Курсор над самим составом: держаться после его ухода не за что.
    bench.point_at(Role::Button, "Choose where to save…");
    bench
        .window
        .app()
        .apply_diagnostics(DiagnosticsAction::DropReport);
    bench.window.harness.step();
    let at_once = bench.rect_of(Role::Button, "Recording settings");
    bench.window.settle();
    let later = bench.rect_of(Role::Button, "Recording settings");
    assert_eq!(at_once, later);
}

/// Список раскрыт: страница под ним замерла, а беда покажется, когда выбор сделан.
#[test]
fn an_open_list_holds_the_page_until_the_choice_is_made() {
    let mut bench = Bench::new(quick(|_| {}));
    bench.open_page();
    open_settings(&mut bench.window);
    press(&mut bench.window, "Part by part");
    let (role, label) = (Role::ComboBox, "Playback, Memory: Events");
    let place = bench.point_at(role, label);
    bench.click_there(place);
    let choice = bench.rect_of(Role::Button, "Nothing");
    let stood = bench.rect_of(role, label);
    // Курсор ушёл со списка: держит страницу уже не он.
    bench.window.harness.hover_at(Pos2::new(1.0, 1.0));
    bench.fail_a_frame();
    bench.wait_for_troubles(1);
    assert_eq!(bench.cards(), 0, "список бед ждёт, пока выбирают");
    assert_eq!(bench.rect_of(role, label), stood);
    assert_eq!(bench.rect_of(Role::Button, "Nothing"), choice);
    bench.click_there(choice.center());
    let levels = &bench.window.app().workspace().settings().black_box;
    let level = levels.memory.levels.of(Subsystem::Playback);
    assert_eq!(level, trace::Level::Off);
    bench.wait("карточка беды", |window| cards(window) == 1);
}

/// Кнопка нажата, беда пришла, кнопку отпустили: щелчок состоялся.
#[test]
fn a_press_is_not_lost_to_a_trouble() {
    let mut bench = Bench::new(quick(|_| {}));
    open_problems(&mut bench);
    let place = bench.point_at(Role::CheckBox, "A late frame");
    bench.window.harness.drag_at(place);
    bench.window.harness.step();
    bench.fail_a_frame();
    // Дольше щелчка кнопку не держат.
    bench.wait_without_frames();
    bench.window.harness.step();
    assert_eq!(bench.cards(), 0, "под нажатой кнопкой страница стоит");
    bench.window.harness.drop_at(place);
    bench.window.settle();
    let own = &bench.window.app().workspace().settings().black_box;
    assert!(!own.triggers.long_frame.enabled);
    assert_eq!(bench.cards(), 1);
}

/// Кнопку нажали, а отпускания страница не дождалась: касание отменили или курсор ушёл из окна, окно потеряло внимание. Держать страницу больше
/// некому, и беда на неё приходит. Курсор вернулся, а egui всё ещё считает кнопку нажатой — страница всё равно живёт, и новое нажатие держит
/// её снова.
#[test]
fn a_press_whose_release_was_lost_does_not_hold_the_page() {
    for lost in [Event::PointerGone, Event::WindowFocused(false)] {
        let mut bench = Bench::new(quick(|_| {}));
        open_problems(&mut bench);
        let place = bench.point_at(Role::CheckBox, "A late frame");
        bench.window.harness.drag_at(place);
        bench.window.harness.step();
        bench.window.harness.event(lost.clone());
        bench.window.harness.step();
        bench.fail_a_frame();
        bench.wait("карточка беды", |window| cards(window) == 1);
        bench.window.harness.hover_at(place);
        bench.window.settle();
        let is_down = |bench: &Bench| {
            let context = &bench.window.harness.ctx;
            context.input(|input| input.pointer.any_down())
        };
        assert!(is_down(&bench), "отпускания egui не видел: {lost:?}");
        bench.lose_the_card();
        bench.wait("вторая карточка", |window| cards(window) == 2);

        bench.window.harness.drop_at(place);
        bench.window.settle();
        let place = bench.point_at(Role::CheckBox, "A late frame");
        bench.window.harness.drag_at(place);
        bench.window.harness.step();
        bench.run_out_of_memory();
        bench.wait_for_troubles(3);
        assert_eq!(bench.cards(), 2, "новое нажатие держит страницу");
        bench.window.harness.drop_at(place);
        bench.wait("третья карточка", |window| cards(window) == 3);
    }
}

/// Отпускание левой кнопки потеряно, и egui считает её нажатой до сих пор. Человек вернулся, нажал и отпустил правую: держала страницу
/// она, а не та, старая, и беда на страницу приходит.
#[test]
fn another_button_does_not_bring_back_a_lost_press() {
    for lost in [Event::PointerGone, Event::WindowFocused(false)] {
        let mut bench = Bench::new(quick(|_| {}));
        open_problems(&mut bench);
        let place = bench.point_at(Role::CheckBox, "A late frame");
        bench.press_there(place, PointerButton::Primary);
        bench.window.harness.event(lost);
        bench.window.harness.step();
        bench.window.harness.hover_at(place);
        bench.press_there(place, PointerButton::Secondary);
        bench.fail_a_frame();
        bench.wait_for_troubles(1);
        assert_eq!(bench.cards(), 0, "под правой кнопкой страница стоит");
        bench.release_there(place, PointerButton::Secondary);
        bench.wait("карточка беды", |window| cards(window) == 1);
    }
}

/// Держат двумя кнопками: отпустили одну — вторая держит дальше.
#[test]
fn the_page_is_held_until_the_last_button_is_released() {
    let mut bench = Bench::new(quick(|_| {}));
    open_problems(&mut bench);
    let place = bench.point_at(Role::CheckBox, "A late frame");
    bench.press_there(place, PointerButton::Primary);
    bench.press_there(place, PointerButton::Secondary);
    bench.release_there(place, PointerButton::Secondary);
    bench.fail_a_frame();
    bench.wait_for_troubles(1);
    assert_eq!(bench.cards(), 0);
    bench.release_there(place, PointerButton::Primary);
    bench.wait("карточка беды", |window| cards(window) == 1);
}

/// Настройки закрыли под нажатой кнопкой, а отпускание потерялось вместе с курсором. Открыли снова — старое нажатие страницы не держит.
#[test]
fn a_press_does_not_outlive_the_page() {
    let mut bench = Bench::new(quick(|_| {}));
    open_problems(&mut bench);
    let place = bench.point_at(Role::CheckBox, "A late frame");
    bench.press_there(place, PointerButton::Primary);
    bench.window.press(Modifiers::NONE, Key::Escape);
    assert!(!bench.window.app().state.settings.is_open());
    bench.window.harness.event(Event::PointerGone);
    bench.window.settle();
    bench.open_page();
    bench.fail_a_frame();
    bench.wait("карточка беды", |window| cards(window) == 1);
}

/// До ручки дошли клавишами: сколько бы карточек ни прибавилось выше, пробел переключает её же.
#[test]
fn the_keyboard_stays_on_its_setting() {
    let mut bench = Bench::new(quick(|_| {}));
    open_problems(&mut bench);
    let (role, label) = (Role::CheckBox, "A late frame");
    let harness = &bench.window.harness;
    harness.get_by_role_and_label(role, label).focus();
    bench.window.settle();
    bench.fail_a_frame();
    bench.wait("первая карточка", |window| cards(window) == 1);
    bench.lose_the_card();
    bench.wait("вторая карточка", |window| cards(window) == 2);
    bench.window.press(Modifiers::NONE, Key::Space);
    let own = &bench.window.app().workspace().settings().black_box;
    assert!(!own.triggers.long_frame.enabled);
}

/// Число дописывают в то же поле, хотя выше прибавилась карточка.
#[test]
fn a_number_being_typed_survives_a_trouble() {
    let mut bench = Bench::new(quick(|_| {}));
    open_problems(&mut bench);
    press(&mut bench.window, "Seconds before a problem: 30 s");
    let both = Modifiers::CTRL | Modifiers::COMMAND;
    bench.window.press(both, Key::A);
    let typed = |bench: &mut Bench, digit: &str| {
        bench.window.harness.event(Event::Text(digit.to_owned()));
        bench.window.settle();
    };
    typed(&mut bench, "1");
    bench.fail_a_frame();
    bench.wait_for_words("Save report…");
    typed(&mut bench, "2");
    bench.window.press(Modifiers::NONE, Key::Enter);
    let own = &bench.window.app().workspace().settings().black_box;
    assert_eq!(own.triggers.before, Duration::from_secs(12));
}
