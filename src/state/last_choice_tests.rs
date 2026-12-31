use super::*;
use crate::{
    library::ImportId,
    model::{
        ids::{IdAllocator, MediaId},
        keyframe::StyleParameter,
    },
    test_support::DirectIds as _,
};

const OPENED: MarkerId = MarkerId::from_value(5);

fn key(clip: ClipId) -> KeyframeSelection {
    KeyframeSelection {
        clip,
        parameter: StyleParameter::Opacity.into(),
        at: Time::ZERO,
    }
}

/// Снятый выбор прежнему места не уступает, хотя прежнее всё ещё подсвечено.
#[test]
fn a_dropped_choice_does_not_give_way_to_the_former_one() {
    let mut state = UiState::default();
    let clip = IdAllocator::default().clip();
    state.select_clip(clip);
    state.toggle_key_panel();
    state.choose_keys(vec![key(clip)]);
    assert_eq!(state.last_choice(), LastChoice::Keys);
    state.timeline.keys.clear_selection();
    assert_eq!(state.last_choice(), LastChoice::Nothing);
    assert!(state.is_clip_selected(clip));

    state.choose_new_marker(OPENED);
    assert_eq!(state.last_choice(), LastChoice::Marker(OPENED));
    assert!(state.is_clip_selected(clip), "маркер снял выделение");
    state.marker.clear();
    assert_eq!(state.last_choice(), LastChoice::Nothing);
}

/// Снял выбор сам, и подсвечен остался только клип — Delete снова о нём. Снимать было нечего — цель прежняя.
#[test]
fn what_the_person_lets_go_gives_way_to_what_is_still_lit() {
    let mut state = UiState::default();
    let clip = IdAllocator::default().clip();
    state.select_clip(clip);
    state.toggle_key_panel();
    let chosen = |state: &mut UiState| {
        state.choose_keys(vec![key(clip)]);
        assert_eq!(state.last_choice(), LastChoice::Keys);
    };
    let roads: [fn(&mut UiState, ClipId); 2] = [
        |state, clip| state.toggle_key(key(clip)),
        |state, _| state.leave_keys(),
    ];
    for (road, let_go) in roads.into_iter().enumerate() {
        chosen(&mut state);
        let_go(&mut state, clip);
        assert_eq!(state.last_choice(), LastChoice::Clips, "дорога {road}");
    }

    // Свернуть ряды — не снять выбор: выбран по-прежнему ключ, а не клип под ним.
    chosen(&mut state);
    state.toggle_key_panel();
    assert_eq!(state.last_choice(), LastChoice::Keys);
    state.toggle_key_panel();

    let note = NoteId::from_value(3);
    let roads: [fn(&mut UiState, NoteId); 2] = [
        |state, note| state.toggle_note(note),
        |state, _| state.leave_notes(),
    ];
    for (road, let_go) in roads.into_iter().enumerate() {
        state.choose_notes(vec![note]);
        assert_eq!(state.last_choice(), LastChoice::Notes);
        let_go(&mut state, note);
        assert_eq!(state.last_choice(), LastChoice::Clips, "нота, {road}");
    }

    // Последним выбрали маркер: ключи гаснут, а цель остаётся его.
    state.choose_keys(vec![key(clip)]);
    state.choose_new_marker(OPENED);
    state.leave_keys();
    assert_eq!(state.last_choice(), LastChoice::Marker(OPENED));
    state.leave_marker();
    assert_eq!(state.last_choice(), LastChoice::Clips);

    // Ключ стёрли. Щелчок по линейке снимать уже нечего, и клип целью не становится.
    state.choose_keys(vec![key(clip)]);
    state.drop_choice();
    state.leave_keys();
    assert_eq!(state.last_choice(), LastChoice::Nothing);

    // Ничего больше не подсвечено.
    state.choose_new_marker(OPENED);
    state.clear_selection();
    state.leave_marker();
    assert_eq!(state.last_choice(), LastChoice::Nothing);
}

/// Рамка ставит набор каждый кадр. Пока в нём ничего не поменялось, это всё тот же выбор.
#[test]
fn the_same_set_is_the_same_choice() {
    let mut ids = IdAllocator::default();
    let clips = [ids.clip(), ids.clip()];
    let mut state = UiState::default();
    state.set_selection(&clips, false);
    let turn = state.choice_turn();
    state.set_selection(&clips, false);
    state.set_selection(&clips[..1], true);
    assert_eq!(state.choice_turn(), turn);
    state.choose_new_marker(OPENED);
    state.set_selection(&clips, false);
    assert_eq!(state.last_choice(), LastChoice::Clips);
    let turn = state.choice_turn();
    state.set_selection(&clips[..1], false);
    assert_ne!(state.choice_turn(), turn);
}

/// Закрыл маску, булавки или таблицу сам — перед человеком снова клип. Инструмент закрылся попутно — цели нет.
#[test]
fn only_the_person_returns_from_a_part_to_the_clip() {
    let mut ids = IdAllocator::default();
    let (clip, mask) = (ids.clip(), ids.mask());
    let mut state = UiState::default();
    state.select_clip(clip);
    state.edit_mask(mask);
    state.leave_mask();
    assert_eq!(state.last_choice(), LastChoice::Clips);
    state.edit_mask(mask);
    state.mask_tool.close();
    assert_eq!(state.last_choice(), LastChoice::Nothing);

    let table = TableId::from_value(1);
    state.select_clip(clip);
    state.open_table(table);
    assert_eq!(state.last_choice(), LastChoice::TableCells);
    state.leave_table();
    assert_eq!(state.last_choice(), LastChoice::Clips);
}

/// После маски выбрали другое: её закрытие цели не меняет.
#[test]
fn closing_a_tool_keeps_a_later_choice() {
    let mut ids = IdAllocator::default();
    let (clip, mask, media) = (ids.clip(), ids.mask(), MediaId::from_value(7));
    let mut state = UiState::default();
    state.select_clip(clip);
    state.edit_mask(mask);
    state.choose_card(CardKey::Source(media));
    state.leave_mask();
    let card = LastChoice::Card(CardKey::Source(media));
    assert_eq!(state.last_choice(), card);
    // Щелчок по пустому месту дорожек снимает клипы, а карточка в библиотеке выбрана по-прежнему.
    state.clear_selection();
    assert_eq!(state.last_choice(), card);
}

/// Файл дочитался: у выбранной строки сменился только номер. Выбрали с тех пор другую карточку или клип — их это не касается.
#[test]
fn a_finished_row_changes_only_its_own_choice() {
    let clip = IdAllocator::default().clip();
    let [first, second] = [7, 8].map(MediaId::from_value).map(CardKey::Source);
    let row = CardKey::Import(ImportId::from_value(1));
    let mut state = UiState::default();
    state.choose_card(row);
    state.card_became(row, first);
    assert_eq!(state.last_choice(), LastChoice::Card(first));

    state.choose_card(row);
    state.choose_card(first);
    state.card_became(row, second);
    assert_eq!(state.last_choice(), LastChoice::Card(first));
    assert!(state.library.is_card_selected(first));

    // Строка подсвечена, а последним выбрали клип: подсветка переходит на готовый материал, цель остаётся.
    state.choose_card(row);
    state.select_clip(clip);
    state.card_became(row, second);
    assert_eq!(state.last_choice(), LastChoice::Clips);
    assert!(state.library.is_card_selected(second));
}

/// Стол, который выбирает мимо хозяина, вернул бы прежнюю болезнь: Delete стирал бы выбранное раньше. Поэтому открытых методов
/// выбора у столов нет, а каждое исключение названо здесь вместе с причиной.
#[test]
fn no_desk_chooses_behind_the_owner() {
    const ALLOWED: [(&str, &str); 6] = [
        // Набор клипов лежит в закрытом поле: снаружи `state` до него не дотянуться.
        ("selection.rs", "select_transition"),
        ("selection.rs", "select_only"),
        // Вкладку и инструмент стереть нельзя.
        ("library.rs", "select_tab"),
        ("timeline.rs", "select_tool"),
        // Буквы титра стирает сам набор: пока пишут, клавиши у него.
        ("title_tool.rs", "select"),
        // Соответствия колонок и ручек живут в панели, где Delete ничего не значит.
        ("row_maker.rs", "choose"),
    ];
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/state");
    let mut bypasses = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        // Сам хозяин.
        if ["last_choice.rs", "ui_state.rs"].contains(&file.as_str()) || !file.ends_with(".rs") {
            continue;
        }
        for line in std::fs::read_to_string(&path).unwrap().lines() {
            let Some(rest) = line.trim_start().strip_prefix("pub ") else {
                continue;
            };
            let rest = rest.strip_prefix("const ").unwrap_or(rest);
            let Some((name, input)) = rest.strip_prefix("fn ").and_then(|own| own.split_once('('))
            else {
                continue;
            };
            let chooses = ["choose", "select", "toggle_selected"]
                .iter()
                .any(|verb| name == *verb || name.starts_with(&format!("{verb}_")));
            // Длинный список входов переносят на следующие строки.
            let changes = input.is_empty() || input.starts_with("&mut self");
            if chooses && changes && !ALLOWED.contains(&(file.as_str(), name)) {
                bypasses.push(format!("{file}: {name}"));
            }
        }
    }
    assert!(bypasses.is_empty(), "выбор мимо UiState: {bypasses:?}");
}
