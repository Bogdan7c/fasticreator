//! Шаблон, таблица, ветки и настройки.
use super::*;
use crate::app::equivalence_tests::start::id;
use serde_json::json;

pub(super) const ALL: &[&Intent] = &[
    &TEMPLATE,
    &CELL,
    &ACCEPT,
    &SCRUB,
    &EXPORT_NOWHERE,
    &FORMATS,
    &MARKER,
];

/// Папка, которой нет ни на одной машине.
const NOWHERE: &str = "/nonexistent-folder/film.mp4";

/// Экспорт: заказ у всех один, поэтому и причина отказа одна. Записанное видео сравнивают `neighbour_export_tests`: здесь у каждого исполнителя своя
/// папка.
const EXPORT_NOWHERE: Intent = Intent {
    name: "экспорт в папку, которой нет",
    covers: &["export.video"],
    start: Start::plain,
    hand: |window, _| {
        window.click("Export");
        let output = std::path::Path::new(NOWHERE);
        window.app().export_ui.set_output(output);
        window.settle();
        window.click("Export video");
        window.app().waits_for_exports();
        window.settle();
    },
    program: |speaker, _| {
        let asked = speaker.act("export.video", json!({ "path": NOWHERE }));
        asked.map(drop)
    },
    ends: Ends::Refused("export.no_folder"),
};

/// Замер форматов. Помощник здесь подставной и отвечает сразу, а просьба, очередь и память о форматах настоящие.
const FORMATS: Intent = Intent {
    name: "замер форматов",
    covers: &["cache.measure"],
    start: Start::plain,
    hand: |window, _| {
        window.press(Modifiers::CTRL, Key::Comma);
        window.settle();
        window.click("Render cache");
        // Чисел этого компьютера ещё нет, и страница снимает их сама.
        wait_until(window, "замер идёт", |window| {
            window.app().fake_cache_maker.state().started.len() == 8
        });
        wait_until(window, "замер кончился", |window| {
            !window.app().awaits_trials()
        });
        window.press(Modifiers::NONE, Key::Escape);
    },
    program: |speaker, _| speaker.work("cache.measure", json!({})),
    ends: Ends::Kept,
};

/// Маркер там, где стоит указатель времени.
const MARKER: Intent = Intent {
    name: "маркер",
    covers: &["marker.add"],
    start: Start::plain,
    hand: |window, _| {
        playhead_at_second(window, 1);
        window.press(Modifiers::NONE, Key::M);
    },
    program: |speaker, _| ask(speaker, "marker.add", json!({ "at": "1s" })),
    ends: DONE,
};

/// Шаблон: сохранить графику на полку и пометить её в проекте.
const TEMPLATE: Intent = Intent {
    name: "шаблон",
    covers: &["template.mark", "shelf.put"],
    start: || {
        let start = Start::plain();
        let clips = json!([id(start.shape), id(start.title)]);
        start.prepared(&[("graphic.fold", json!({ "clips": clips }))])
    },
    hand: |window, start| {
        click_chip(window, &start.compound().1);
        click_shown(window, "Save as template");
        // Полка пишется своим потоком, метка приходит после.
        wait_until(
            window,
            "графика помнит шаблон",
            |window| {
                let mut compounds = window.app().document().compounds().iter();
                compounds.any(|entry| entry.template().is_some())
            },
        );
    },
    program: |speaker, start| {
        let (compound, name, clip) = start.compound_with_clip();
        let put = json!({ "shelf": "templates", "name": name, "from": id(clip) });
        speaker.act("shelf.put", put)?;
        let shelf = speaker.read("shelf.list", json!({ "shelf": "templates" }));
        let mark = shelf["items"][0]["mark"].clone();
        let input = json!({ "graphic": compound, "mark": mark });
        ask(speaker, "template.mark", input)
    },
    ends: DONE,
};

/// Таблица: вписать ячейку.
const CELL: Intent = Intent {
    name: "ячейка таблицы",
    covers: &["table.write_cell"],
    start: || {
        let sheet = json!({ "columns": ["Имя"], "rows": [["Анна"], ["Борис"]] });
        let table = json!({ "name": "Гости", "sheet": sheet });
        Start::plain().prepared(&[("table.add", json!({ "table": table }))])
    },
    hand: |window, _| {
        // Карточка таблицы в библиотеке: сетку открывает пункт её меню.
        let card = {
            let named = window.harness.get_all_by_label_contains("Гости");
            let mut in_library = named
                .map(|node| node.rect())
                .filter(|rect| rect.left() < 420.0);
            in_library.next().expect("карточка таблицы").center()
        };
        window.click_at(card, egui::PointerButton::Secondary, Modifiers::NONE);
        window.click("Open table");
        window.click("Cell 1:1");
        window.harness.event(Event::Text("Глеб".to_owned()));
        window.settle();
        window.press(Modifiers::NONE, Key::Enter);
        window.press(Modifiers::NONE, Key::Escape);
    },
    program: |speaker, start| {
        let table = start.project.tables().iter().next().expect("таблица");
        let table = format!("table:{}", table.id().value());
        let input = json!({ "table": table, "row": 0, "column": 0, "text": "Глеб" });
        ask(speaker, "table.write_cell", input)
    },
    ends: DONE,
};

/// Ветки: завести вариант, поправить в нём и принять правку в главную.
pub(super) const ACCEPT: Intent = Intent {
    name: "принять ветку",
    covers: &["variant.make", "variant.accept"],
    start: Start::plain,
    hand: |window, _| {
        window.click("File");
        window.click("New Variant…");
        window
            .harness
            .get_by_label("Variant name")
            .type_text("Bright");
        window.settle();
        window.click("Create");
        wait_until(window, "ветка показана", |window| {
            window.harness.query_by_label("Variant: Bright").is_some()
        });
        click_chip(window, "Rectangle");
        window.press(Modifiers::NONE, Key::Delete);
        // Вместе с фигурой уходит и опустевшая дорожка: перемен две.
        open_variants(window);
        window.click("More about Bright");
        window.click("Take changes…");
        wait_until(window, "перемены посчитаны", |window| {
            window.harness.query_by_label("Take 2 changes").is_some()
        });
        window.click("Take 2 changes");
        window.settle();
    },
    program: |speaker, start| {
        let made = speaker.act("variant.make", json!({ "name": "Bright" }))?;
        let made = VariantId(made["id"].as_u64().expect("номер ветки"));
        let clips = json!({ "clips": [id(start.shape)] });
        speaker.edit(made, &[("clip.delete", clips)])?;
        let accept = json!({
            "from": made,
            "at": speaker.revision(made),
            "into_at": speaker.revision(VariantId::MAIN),
            // Окно подписывает шаг истории названием ветки.
            "label": "Bright",
        });
        speaker.act("variant.accept", accept).map(drop)
    },
    ends: DONE,
};

/// Настройки: не останавливать показ при перемотке.
const SCRUB: Intent = Intent {
    name: "настройка",
    covers: &["settings.set"],
    start: Start::plain,
    hand: |window, _| {
        window.press(Modifiers::CTRL, Key::Comma);
        window.settle();
        window.click("Playback");
        window
            .harness
            .get_by_role_and_label(Role::CheckBox, "Pause while scrubbing")
            .click();
        window.settle();
    },
    program: |speaker, _| {
        let values = json!({ "values": { "playback.pause_on_scrub": false } });
        speaker.act("settings.set", values).map(drop)
    },
    ends: Ends::Kept,
};

/// Меню веток открывается по названию показанной.
fn open_variants(window: &mut Window) {
    window.harness.get_by_label_contains("Variant: ").click();
    window.settle();
}

#[test]
fn a_saved_template_is_the_same_by_every_way() {
    all_ways_agree(&TEMPLATE);
}

#[test]
fn a_written_cell_is_the_same_by_every_way() {
    all_ways_agree(&CELL);
}

#[test]
fn an_accepted_branch_is_the_same_by_every_way() {
    all_ways_agree(&ACCEPT);
}

#[test]
fn a_changed_setting_is_the_same_by_every_way() {
    all_ways_agree(&SCRUB);
}
