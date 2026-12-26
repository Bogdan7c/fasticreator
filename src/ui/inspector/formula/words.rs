//! Из чего складывают формулу: готовые примеры, имена и функции с пояснениями.
use super::draft::Draft;
use crate::widgets::control::Selection;
use crate::{
    config::AppConfig,
    model::lead::LeadFormula,
    theme::fonts,
    widgets::menu::{menu_choice_row, menu_header},
};
use egui::{Popup, PopupCloseBehavior, Response, ScrollArea, Ui};
use formula::{FUNCTIONS, Kind, Repeats};

const WIDTH: f32 = 330.0;
const MOST_HEIGHT: f32 = 420.0;
/// Размер букв формулы: в поле и в списке ссылок.
pub(super) const TEXT_SIZE: f32 = 12.0;

/// Готовая формула: с неё начинают, а числа меняют под себя.
struct Example {
    text: &'static str,
    about: &'static str,
}

const EXAMPLES: [Example; 6] = [
    Example {
        text: "value + shake(2, 10)",
        about: "Shakes: twice a second, by up to 10",
    },
    Example {
        text: "value + sin(time * 3) * 10",
        about: "Swings there and back by 10",
    },
    Example {
        text: "value + time * 10",
        about: "Keeps moving: 10 more every second",
    },
    Example {
        text: "value * smoothstep(0, 1, time)",
        about: "Grows from zero during the first second",
    },
    Example {
        text: "time > 1",
        about: "Turns on after a second",
    },
    Example {
        text: "time % 1 < 0.5",
        about: "Blinks once a second",
    },
];

/// То же для ручек, где у каждой копии клипа своё значение.
const COPY_EXAMPLES: [Example; 4] = [
    Example {
        text: "value + index * 10",
        about: "Every next copy gets 10 more",
    },
    Example {
        text: "value + sin(time * 3 + index * 0.5) * 20",
        about: "A wave runs through the copies",
    },
    Example {
        text: "value * smoothstep(index * 0.1, index * 0.1 + 0.5, time)",
        about: "The copies grow one after another",
    },
    Example {
        text: "value + rand(index) * 50",
        about: "Every copy differs by chance",
    },
];

/// Имена, которые понятны там же.
const COPY_NAMES: [(&str, &str); 2] = [
    ("index", "The number of the copy, the first one is 0"),
    ("count", "How many copies there are"),
];

/// Имена, которые понятны в любой формуле.
const NAMES: [(&str, &str); 4] = [
    ("value", "This control’s own value or keyframes"),
    ("time", "Seconds from the start of the clip"),
    ("pi", "3.14159…"),
    ("if time > 1 { 100 } else { 0 }", "One value or another"),
];

/// Список под кнопкой. Щелчок ставит написанное туда, где стоит курсор.
pub(super) fn menu(
    button: &Response,
    config: &AppConfig,
    place: (Kind, Repeats),
    draft: &mut Draft,
) {
    Popup::menu(button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|menu| {
            menu.set_width(WIDTH);
            menu.spacing_mut().item_spacing.y = 2.0;
            ScrollArea::vertical()
                .max_height(MOST_HEIGHT)
                .show(menu, |list| rows(list, config, place, draft));
        });
}

fn rows(list: &mut Ui, config: &AppConfig, (gives, repeats): (Kind, Repeats), draft: &mut Draft) {
    menu_header(list, "Ready to use", config);
    let suits = |example: &&Example| {
        let formula = LeadFormula::new(example.text.to_owned(), 0, gives, Vec::new());
        formula.standing(repeats).is_right()
    };
    // Обычной ручке слова копий непонятны, и такие примеры ей не подходят сами.
    let examples = COPY_EXAMPLES.iter().chain(&EXAMPLES);
    for example in examples.filter(suits) {
        if row(list, config, example.text, example.about) {
            draft.selected = 0..draft.text.len();
            let end = example.text.len();
            draft.insert(example.text, end..end);
        }
    }
    menu_header(list, "Names", config);
    let copies = COPY_NAMES.into_iter();
    let copies = copies.filter(|_| repeats == Repeats::PerCopy);
    for (name, about) in copies.chain(NAMES) {
        if row(list, config, name, about) {
            draft.insert(name, name.len()..name.len());
        }
    }
    menu_header(list, "Functions", config);
    for function in &FUNCTIONS {
        if row(list, config, function.usage, function.about) {
            // Выделено всё внутри скобок: его сразу заменяют своим.
            let inside = function.name.len() + 1..function.usage.len() - 1;
            draft.insert(function.usage, inside);
        }
    }
}

fn row(list: &mut Ui, config: &AppConfig, text: &str, about: &str) -> bool {
    let is_chosen = menu_choice_row(list, text, about, Selection::Normal, config).clicked();
    if is_chosen {
        list.close();
    }
    is_chosen
}

/// Как выглядит формула в поле: ошибка подчёркнута.
pub(super) fn laid_out(
    text: &str,
    wrong: Option<&std::ops::Range<usize>>,
    config: &AppConfig,
    width: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    let plain = egui::TextFormat::simple(fonts::digits(TEXT_SIZE), config.theme.text_primary);
    let marked = egui::TextFormat {
        underline: egui::Stroke::new(1.5, config.theme.accent),
        ..plain.clone()
    };
    // Ошибка посчитана для набранного мигом раньше: буквы под ней могли уже исчезнуть.
    let wrong = wrong.filter(|at| text.get((*at).clone()).is_some());
    let (from, to) = wrong.map_or((text.len(), text.len()), |at| (at.start, at.end));
    for (part, format) in [
        (&text[..from], &plain),
        (&text[from..to], &marked),
        (&text[to..], &plain),
    ] {
        if !part.is_empty() || text.is_empty() {
            job.append(part, 0.0, format.clone());
        }
    }
    job
}
