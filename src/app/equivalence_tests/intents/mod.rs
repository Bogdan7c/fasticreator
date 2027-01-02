//! Намерения: по одному-два на каждую область правок. У каждого — что делает рука и о чём просит программа.
use super::{compare::all_ways_agree, speaker::Speaker, start::Start, *};
use crate::app::editing_tests::{PRIMARY, Window};
use egui::{Event, Key, Modifiers, Pos2, accesskit::Role};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::Value;

/// Намерения области: у каждого своя проверка, и все вместе они — список `ALL`. Врозь список и проверки расходятся: намерение числилось бы сверенным, а не сверял бы его никто.
macro_rules! checked {
    ($($check:ident: $intent:ident),+ $(,)?) => {
        pub(super) const ALL: &[&Intent] = &[$(&$intent),+];
        $(
            #[test]
            fn $check() {
                all_ways_agree(&$intent);
            }
        )+
    };
}

mod ahead;
mod editing;
mod files;
mod gestures;
mod matching;
mod objects;
mod picture;
mod project;
mod sound;
mod steady;

/// Все намерения стенда: по ним же считают, какие операции языка не проверяет никто.
/// Намерения, на которых проверяют ещё и отдельный процесс службы и смену вида окна.
pub(super) const DIM: &Intent = &editing::DIM;
#[cfg(unix)]
pub(super) const LOCKED: &Intent = &editing::LOCKED;
pub(super) const ACCEPT: &Intent = &project::ACCEPT;

pub(super) const CUT_WORD: &Intent = &sound::CUT_WORD;

pub(super) fn all() -> impl Iterator<Item = &'static Intent> {
    let areas = [
        ahead::ALL,
        editing::ALL,
        gestures::ALL,
        objects::ALL,
        steady::ALL,
        matching::ALL,
        picture::ALL,
        sound::ALL,
        project::ALL,
        files::ALL,
    ];
    areas.into_iter().flatten().copied()
}

/// Чем намерение кончается.
#[derive(Clone, Copy)]
pub(super) enum Ends {
    /// Сделано; одна отмена в этой ветке возвращает всё.
    Done {
        undo_in: VariantId,
        /// Чего кадрам не хватит и у руки: подставной исполнитель на диск ничего не кладёт.
        lacks: &'static [&'static str],
    },
    /// Сделано, но истории это не касается: настройки и полки отменой не возвращают.
    Kept,
    /// Сделано вне проекта и вне настроек. След — файл, например — сверяет само намерение.
    Outside,
    /// Сделано, но документа это не касается. Что вышло, говорит чтение: его имя и вход.
    Told {
        by: &'static str,
        about: fn(&Start) -> Value,
        /// Чего кадрам не хватит и у руки: подставной исполнитель говорит «готово», а на диск ничего не кладёт.
        lacks: &'static [&'static str],
    },
    /// Ядро отказало этой причиной.
    Refused(&'static str),
}

const DONE: Ends = Ends::Done {
    undo_in: VariantId::MAIN,
    lacks: &[],
};

pub(super) struct Intent {
    pub(super) name: &'static str,
    /// Операции и действия языка, которые намерение проверяет.
    pub(super) covers: &'static [&'static str],
    pub(super) start: fn() -> Start,
    pub(super) hand: fn(&mut Window, &Start),
    pub(super) program: fn(&mut dyn Speaker, &Start) -> Result<(), String>,
    pub(super) ends: Ends,
}

/// Всё, что на таймлайне, ниже этой высоты окна.
const TIMELINE_TOP: f32 = 440.0;

/// Щёлкает по клипу с этой подписью на таймлайне.
pub(super) fn click_chip(window: &mut Window, label: &str) {
    window.catch_up();
    let chip: Pos2 = {
        let nodes = window.harness.get_all_by_label_contains(label);
        let mut chips = nodes
            .map(|node| node.rect())
            .filter(|rect| rect.top() > TIMELINE_TOP);
        chips.next().expect("клипа нет на таймлайне").center()
    };
    window.click_at(chip, PRIMARY, Modifiers::NONE);
}

/// Ставит указатель времени клавишами: десять кадров за нажатие, в проекте тридцать кадров в секунду.
pub(super) fn playhead_at_second(window: &mut Window, second: u32) {
    for _ in 0..second * 3 {
        window.press(Modifiers::SHIFT, Key::ArrowRight);
    }
}

/// Печатает в то, что сейчас держит клавиатуру, вместо прежнего.
pub(super) fn retype(window: &mut Window, text: &str) {
    window.catch_up();
    window.press(Modifiers::CTRL | Modifiers::COMMAND, Key::A);
    window.harness.event(Event::Text(text.to_owned()));
    window.settle();
}

/// Выбирает строку списка, который стоит в одном ряду с этой подписью: у самих списков имени нет, а показывают одно и то же и соседние.
pub(super) fn choose_beside(window: &mut Window, label: &str, row: &str) {
    window.catch_up();
    {
        let words = window.harness.get_by_label(label);
        words.scroll_to_me();
    }
    window.settle();
    {
        let level = window.harness.get_by_label(label).rect().center().y;
        let away = |own: &egui_kittest::Node<'_>| (own.rect().center().y - level).abs();
        let lists = window.harness.get_all_by_role(Role::ComboBox);
        let nearest = lists.min_by(|a, b| away(a).total_cmp(&away(b)));
        nearest.expect("списка нет").click();
    }
    window.settle();
    window.click(row);
}

/// Прокручивает панель к виджету с этой подписью и нажимает на него: ниже края окна щелчок не доходит.
pub(super) fn click_shown(window: &mut Window, label: &str) {
    window.catch_up();
    window.harness.get_by_label(label).scroll_to_me();
    window.settle();
    window.click(label);
}

/// Вписывает число в поле инспектора с этим именем: щелчок по числу, новое значение, Enter. Подпись поля — имя и значение.
pub(super) fn type_number(window: &mut Window, field: &str, number: &str) {
    window.catch_up();
    let start = format!("{field}: ");
    let is_it = |node: &egui_kittest::Node<'_>| {
        let label = node.accesskit_node().label();
        label.is_some_and(|label| label.starts_with(&start))
    };
    {
        let mut fields = window.harness.get_all_by_role(Role::SpinButton);
        fields.find(is_it).expect("поле числа").scroll_to_me();
    }
    window.settle();
    {
        let mut fields = window.harness.get_all_by_role(Role::SpinButton);
        fields.find(is_it).expect("поле числа").click();
    }
    window.settle();
    retype(window, number);
    window.press(Modifiers::NONE, Key::Enter);
}

/// Нажимает самую левую кнопку с этой подписью: у вкладок библиотеки есть тёзки в инспекторе.
pub(super) fn click_leftmost(window: &mut Window, label: &str) {
    window.catch_up();
    {
        let nodes = window
            .harness
            .get_all_by_role_and_label(Role::Button, label);
        let leftmost = nodes.min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()));
        leftmost.expect("такой кнопки нет").click();
    }
    window.deliver();
}

/// Шагает окном, пока не станет так: ответы ядра и свои потоки окно разбирает по кадрам.
pub(super) fn wait_until(window: &mut Window, what: &str, is_done: impl Fn(&mut Window) -> bool) {
    window.wait_until(what, is_done);
    window.settle();
}

/// Одна операция в главной ветке.
pub(super) fn ask(speaker: &mut dyn Speaker, op: &'static str, input: Value) -> Result<(), String> {
    speaker.edit(VariantId::MAIN, &[(op, input)])
}
