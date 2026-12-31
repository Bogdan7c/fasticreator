//! Инструмент и ноты руками: плитка становится клипом, сетка под ним принимает ноты, а правка любой из них — один шаг отмены.
use super::editing_tests::{PRIMARY, Window, seconds};
use crate::{
    editor::{CompoundEdit, EditorCommand},
    library::{AudioShelf, CardKey, LibraryTab},
    model::{
        ids::NoteId,
        pattern::Note,
        project::{Clip, LinkPolicy, TrackKind},
    },
    ui::settings::SettingsAction,
    workspace::{NoteGrid, PanelId, WorkspaceAction},
};
use egui::{Key, Modifiers, Pos2, Rect};
use egui_kittest::kittest::Queryable as _;
use sound::{Anchor, Beat};

const NONE: Modifiers = Modifiers::NONE;

/// Окно с одним видео, под которое щелчком по плитке поставили колокольчик.
pub(in crate::app) fn window_with(instrument: &str) -> Window {
    let mut window = Window::new();
    let library = &mut window.app().state.library;
    library.select_tab(LibraryTab::Audio);
    library.audio_shelf = AudioShelf::Instruments;
    // Клип и сетка занимают всё время монтажа: так проще целиться.
    window.app().state.timeline.notes.choices.height = Some(162.0);
    window.settle();
    window.click(instrument);
    window
}

fn instrument_clip(window: &Window) -> Clip {
    let clips = window.clips(TrackKind::Audio).into_iter();
    let mut clips = clips.filter(|clip| clip.performance().is_some());
    clips.next().expect("клип с инструментом").clone()
}

/// Ноты по порядку появления.
fn notes(window: &Window) -> Vec<(NoteId, Note)> {
    let clip = instrument_clip(window);
    let (pattern, _) = clip.performance().unwrap().pattern().unwrap();
    let document = window.harness.state().document();
    let pattern = document.patterns().get(pattern).unwrap();
    let notes = pattern.notes();
    notes.map(|(_, id, note)| (id, note.clone())).collect()
}

/// Ноты числами: начало и конец в четвертях, высота.
pub(in crate::app) fn score(window: &Window) -> Vec<(f64, f64, f32)> {
    let quarters = |anchor| match anchor {
        Anchor::Beat(beat) => beat.places() as f64 / Beat::new(1, 0, 1).places() as f64,
        Anchor::Time(at) => panic!("нота не на сетке: {at:?}"),
    };
    let notes = notes(window).into_iter();
    notes
        .map(|(_, note)| (quarters(note.from), quarters(note.to), note.pitch))
        .collect()
}

fn grid(window: &Window) -> Rect {
    window.harness.get_by_label("Draw notes here").rect()
}

/// Середина строки `row` снизу в этой четверти такта от начала клипа.
pub(in crate::app) fn place(window: &Window, quarter: f64, row: usize) -> Pos2 {
    let grid = grid(window);
    let clip = instrument_clip(window);
    let at = clip.start().as_secs_f64() + quarter * 0.5;
    let project = window.harness.state().document().content_duration();
    let x = grid.left() + grid.width() * (at / project.as_secs_f64()) as f32;
    // Строки занимают сетку целиком, поэтому они чуть выше заданного.
    let least = window.harness.state().config.layout.notes.row;
    let height = grid.height() / (grid.height() / least).floor();
    let y = grid.bottom() - height * (row as f32 + 0.5);
    Pos2::new(x, y)
}

pub(in crate::app) fn drag(window: &mut Window, from: Pos2, to: Pos2) {
    window.harness.hover_at(from);
    window.settle();
    window.harness.drag_at(from);
    window.settle();
    for step in 1..=4 {
        let way = (to - from) * step as f32 / 4.0;
        window.harness.hover_at(from + way);
        window.settle();
    }
    window.harness.drop_at(to);
    window.settle();
}

#[test]
fn a_tile_becomes_a_clip_of_four_bars_and_opens_its_grid() {
    let mut window = Window::new();
    assert!(window.harness.query_by_label("Draw notes here").is_none());
    let library = &mut window.app().state.library;
    library.select_tab(LibraryTab::Audio);
    window.settle();
    window.click("Instruments");
    window.click("Bell");
    let clip = instrument_clip(&window);
    assert_eq!((clip.start(), clip.end()), (seconds(0.0), seconds(8.0)));
    assert_eq!(window.app().state.selection().clips(), [clip.id()]);
    assert!(grid(&window).height() > 100.0);
    // Другой клип — и сетки нет: монтажу она не мешает.
    let video = window.video(0);
    window.app().state.select_clip(video);
    window.settle();
    assert!(window.harness.query_by_label("Draw notes here").is_none());
}

/// Щелчок ставит восьмую на сетку, протяжка — ноту нужной длины; каждая — один шаг отмены.
#[test]
fn notes_are_clicked_in_and_drawn() {
    let mut window = window_with("Bell");
    let at = place(&window, 1.2, 0);
    window.click_at(at, PRIMARY, NONE);
    assert_eq!(score(&window), [(1.0, 1.5, 60.0)]);
    let (from, to) = (place(&window, 4.1, 2), place(&window, 6.3, 2));
    drag(&mut window, from, to);
    assert_eq!(score(&window)[1..], [(4.0, 6.5, 65.0)]);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(score(&window).len(), 1);
    window.press(Modifiers::CTRL, Key::Z);
    assert!(score(&window).is_empty());
}

#[test]
fn a_note_is_moved_by_the_scale_stretched_and_deleted() {
    let mut window = window_with("Bell");
    let at = place(&window, 2.1, 0);
    window.click_at(at, PRIMARY, NONE);
    // Две строки вверх — это фа, а не ре: сетка идёт по ладу.
    let (from, to) = (place(&window, 2.2, 0), place(&window, 5.2, 2));
    drag(&mut window, from, to);
    assert_eq!(score(&window), [(5.0, 5.5, 65.0)]);
    let (from, to) = (place(&window, 5.48, 2), place(&window, 7.48, 2));
    drag(&mut window, from, to);
    assert_eq!(score(&window), [(5.0, 7.5, 65.0)]);
    window.press(NONE, Key::Delete);
    assert!(score(&window).is_empty());
    assert_eq!(instrument_clip(&window).start(), seconds(0.0), "клип цел");
    window.press(Modifiers::CTRL, Key::Z);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(score(&window), [(5.0, 5.5, 65.0)]);
}

/// Escape посреди жеста возвращает ноту на место.
#[test]
fn escape_puts_the_note_back() {
    let mut window = window_with("Bell");
    let at = place(&window, 2.1, 0);
    window.click_at(at, PRIMARY, NONE);
    let (from, to) = (place(&window, 2.2, 0), place(&window, 6.2, 3));
    window.harness.hover_at(from);
    window.settle();
    window.harness.drag_at(from);
    window.settle();
    window.harness.hover_at(to);
    window.settle();
    assert_ne!(score(&window), [(2.0, 2.5, 60.0)], "нота едет за рукой");
    window.press(NONE, Key::Escape);
    window.harness.drop_at(to);
    window.settle();
    assert_eq!(score(&window), [(2.0, 2.5, 60.0)]);
}

/// Свободная нота стоит во времени: темп её не двигает, а ту, что на сетке, двигает.
#[test]
fn a_free_note_does_not_follow_the_tempo() {
    let mut window = window_with("Bell");
    let at = place(&window, 4.1, 0);
    window.click_at(at, PRIMARY, NONE);
    window.app().state.timeline.notes.choices.grid = NoteGrid::Free;
    window.settle();
    let at = place(&window, 8.0, 1);
    window.click_at(at, PRIMARY, NONE);
    let free = notes(&window)[1].1.clone();
    assert!(matches!(free.from, Anchor::Time(_)), "{free:?}");
    let starts = |window: &Window| {
        let document = window.harness.state().document();
        let played = document.played_notes(&instrument_clip(window)).into_iter();
        let starts = played.map(|note| note.timeline.start().as_secs_f64());
        starts.collect::<Vec<_>>()
    };
    let before = starts(&window);
    let tempo = crate::model::music::Bpm::new(60.0).unwrap();
    let edit = crate::model::project::MusicEdit::Tempo(tempo);
    window
        .app()
        .apply_command(crate::editor::EditorCommand::EditMusic(edit));
    window.settle();
    let after = starts(&window);
    assert_eq!((before[0], after[0]), (2.0, 4.0));
    assert_eq!(before[1], after[1]);
}

/// Мимо клипа ноту не поставить: её никто не услышал бы.
#[test]
fn no_note_is_placed_past_the_clip() {
    let mut window = window_with("Bell");
    let clip = instrument_clip(&window);
    window
        .app()
        .apply_command(crate::editor::EditorCommand::TrimClip {
            clip: clip.id(),
            edge: crate::model::project::ClipEdge::End,
            at: seconds(4.0),
        });
    window.settle();
    let at = place(&window, 12.0, 0);
    window.click_at(at, PRIMARY, NONE);
    assert!(score(&window).is_empty());
    let at = place(&window, 6.1, 0);
    window.click_at(at, PRIMARY, NONE);
    assert_eq!(score(&window), [(6.0, 6.5, 60.0)]);
}

/// На закрытой дорожке ноты целы.
#[test]
fn a_locked_track_keeps_its_notes() {
    let mut window = window_with("Bell");
    let at = place(&window, 1.1, 0);
    window.click_at(at, PRIMARY, NONE);
    let clip = instrument_clip(&window).id();
    let tracks = window.app().document().tracks().iter();
    let track = tracks
        .filter(|track| track.clip(clip).is_some())
        .map(|track| track.id())
        .next()
        .unwrap();
    window
        .app()
        .apply_command(crate::editor::EditorCommand::SetTrackState {
            track,
            state: crate::model::project::TrackState::Lock(true),
        });
    window.settle();
    for quarter in [1.1, 5.1] {
        let at = place(&window, quarter, 0);
        window.click_at(at, PRIMARY, NONE);
    }
    let (from, to) = (place(&window, 1.1, 0), place(&window, 4.1, 2));
    drag(&mut window, from, to);
    assert_eq!(score(&window), [(1.0, 1.5, 60.0)]);
}

/// Вид сетки помнят настройки, а свёрнутая занимает одну строку.
#[test]
fn the_grid_folds_and_is_remembered() {
    let mut window = window_with("Bell");
    window.click("Note grid");
    assert!(window.harness.query_by_label("Draw notes here").is_none());
    window.click("Note grid");
    window.click("All 12 notes");
    let settings = window.app().workspace.memory().notes;
    assert!(settings.open && settings.every_note);
    let at = place(&window, 0.1, 1);
    window.click_at(at, PRIMARY, NONE);
    assert_eq!(score(&window), [(0.0, 0.5, 61.0)]);
}

/// Сетка раскрылась и закрыла низ таймлайна, но дорожка самого инструмента осталась на виду.
#[test]
fn the_track_of_a_new_instrument_stays_in_sight() {
    let mut window = Window::new();
    for _ in 0..6 {
        let video = window.video(0);
        window.app().state.select_clip(video);
        window.settle();
        window.press(Modifiers::CTRL, Key::D);
    }
    let library = &mut window.app().state.library;
    library.select_tab(LibraryTab::Audio);
    library.audio_shelf = AudioShelf::Instruments;
    window.settle();
    window.click("Drum");
    // Прокрутка видна со следующего кадра.
    window.settle();
    let grid = grid(&window);
    let chips = window.harness.get_all_by_label_contains("Drum");
    let is_shown = |rect: Rect| rect.top() > 440.0 && rect.bottom() <= grid.top();
    let places: Vec<Rect> = chips.map(|chip| chip.rect()).collect();
    let is_seen = places.iter().copied().any(is_shown);
    assert!(is_seen, "{places:?} {grid:?}");
}

/// Инструмент меняют, не трогая нот; ручка с ключом едет, а без ключа одна на все клипы.
#[test]
fn the_inspector_changes_the_sound_and_keeps_the_notes() {
    let mut window = window_with("Bell");
    let at = place(&window, 1.1, 0);
    window.click_at(at, PRIMARY, NONE);
    window.open_inspector_tab("Audio");
    {
        let role = egui::accesskit::Role::ComboBox;
        let list = window.harness.get_all_by_role(role);
        let mut own = list.filter(|list| list.value().as_deref() == Some("Bell"));
        own.next().expect("список инструментов").click();
    }
    window.settle();
    // Плитка с тем же именем лежит в библиотеке слева.
    let rows = window.harness.get_all_by_label("Pad");
    let row = rows.max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()));
    row.expect("строка списка").click();
    window.settle();
    let clip = instrument_clip(&window);
    let found = clip.performance().unwrap().found().unwrap().clone();
    assert_eq!(found.kind.name, "pad");
    assert_eq!(score(&window), [(1.0, 1.5, 60.0)]);
    window.click_control("In a loop");
    let (_, repeats) = instrument_clip(&window)
        .performance()
        .unwrap()
        .pattern()
        .unwrap();
    assert_eq!(repeats, crate::model::performance::Repeats::Round);
}

/// Без физики слушать нечего, и об этом сказано; с ней инструмент отвечает на удары, а ноты ждут.
#[test]
fn an_instrument_answers_hits_and_goes_back_to_its_notes() {
    use crate::{
        editor::PhysicsEdit,
        model::physics::{Physics, PhysicsRole},
    };
    let mut window = window_with("Bell");
    let at = place(&window, 1.1, 0);
    window.click_at(at, PRIMARY, NONE);
    window.open_inspector_tab("Audio");
    window.click_control("Hits of…");
    let plays_hits = |window: &Window| {
        instrument_clip(window)
            .performance()
            .unwrap()
            .hits()
            .cloned()
    };
    assert_eq!(plays_hits(&window), None);
    let video = window.video(0);
    let physics = Physics::new(PhysicsRole::Solid);
    window.app().apply_command(EditorCommand::EditPhysics {
        clip: video,
        edit: PhysicsEdit::Add(Box::new(physics)),
    });
    window.settle();
    window.click_control("Hits of…");
    assert_eq!(plays_hits(&window).unwrap().of, [video]);
    assert!(
        window.harness.query_by_label("Draw notes here").is_none(),
        "рисовать нечего"
    );
    window.click_control("Notes");
    assert_eq!(plays_hits(&window), None);
    assert_eq!(score(&window), [(1.0, 1.5, 60.0)]);
}

/// Выбранные ноты копируют, ведут стрелками и убирают клавишами, а клип под ними и указатель стоят.
#[test]
fn keys_edit_the_selected_notes_and_not_the_clip() {
    let mut window = window_with("Bell");
    for (quarter, row) in [(0.1, 0), (1.1, 2)] {
        let at = place(&window, quarter, row);
        window.click_at(at, PRIMARY, NONE);
    }
    // Щелчок по ноте выбирает её, Ctrl+A — все ноты паттерна.
    let at = place(&window, 1.1, 2);
    window.click_at(at, PRIMARY, NONE);
    window.press(Modifiers::CTRL, Key::A);
    assert_eq!(window.app().state.timeline.notes.selected().len(), 2);
    let playhead = window.app().state.player.playhead();
    window.press(Modifiers::CTRL, Key::D);
    let first = [(0.0, 0.5, 60.0), (1.0, 1.5, 65.0)];
    assert_eq!(score(&window)[..2], first);
    // Фраза в полторы доли повторяется с целой.
    assert_eq!(score(&window)[2..], [(2.0, 2.5, 60.0), (3.0, 3.5, 65.0)]);
    // Выбраны копии: стрелки ведут их, а не оригиналы.
    window.press(NONE, Key::ArrowRight);
    window.press(NONE, Key::ArrowUp);
    assert_eq!(score(&window)[..2], first);
    assert_eq!(score(&window)[2..], [(2.5, 3.0, 63.0), (3.5, 4.0, 67.0)]);
    window.press(Modifiers::SHIFT, Key::ArrowLeft);
    assert_eq!(score(&window)[2..], [(0.0, 0.5, 63.0), (1.0, 1.5, 67.0)]);
    window.press(NONE, Key::Delete);
    assert_eq!(score(&window), first);
    let clip = instrument_clip(&window);
    assert_eq!((clip.start(), clip.end()), (seconds(0.0), seconds(8.0)));
    assert_eq!(window.app().state.player.playhead(), playhead);
    assert_eq!(
        window.clips(TrackKind::Audio).len(),
        2,
        "клип не скопирован"
    );
    // Ноты больше не выбраны — и клавиши снова о клипе и указателе.
    window.press(NONE, Key::ArrowRight);
    assert!(window.app().state.player.playhead() > playhead);
}

/// С Shift протяжка по пустому месту выбирает, а не рисует.
#[test]
fn a_frame_picks_the_notes_it_touches() {
    let mut window = window_with("Bell");
    for quarter in [0.1, 4.1, 10.1] {
        let at = place(&window, quarter, 1);
        window.click_at(at, PRIMARY, NONE);
    }
    let (from, to) = (place(&window, 3.0, 3), place(&window, 12.0, 0));
    window
        .harness
        .event(egui::Event::ModifiersChanged(Modifiers::SHIFT));
    drag(&mut window, from, to);
    window.harness.event(egui::Event::ModifiersChanged(NONE));
    window.settle();
    assert_eq!(score(&window).len(), 3, "ничего не нарисовано");
    let known = notes(&window);
    let selected = window.app().state.timeline.notes.selected().to_vec();
    assert_eq!(selected, [known[1].0, known[2].0]);
}

/// Бас открывает сетку там, где он звучит.
#[test]
fn a_bass_opens_its_own_octave() {
    let mut window = window_with("Bass");
    let at = place(&window, 0.1, 0);
    window.click_at(at, PRIMARY, NONE);
    assert_eq!(score(&window), [(0.0, 0.5, 36.0)]);
}

/// Нота встаёт в строку под указателем, как бы события мыши ни легли по кадрам.
#[test]
fn quick_clicks_land_on_their_own_rows() {
    let clicks = [(0.1, 5), (1.6, 3), (3.1, 4), (4.1, 3), (5.6, 1), (7.1, 2)];
    let wanted = [
        (0.0, 72.0),
        (1.5, 67.0),
        (3.0, 70.0),
        (4.0, 67.0),
        (5.5, 63.0),
        (7.0, 65.0),
    ];
    // Сколько событий приходит за один кадр: от одного до целого щелчка с переходом к следующему.
    for at_once in 1..=7 {
        let mut window = window_with("Bell");
        let mut events = Vec::new();
        for (quarter, row) in clicks {
            let pos = place(&window, quarter, row);
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: PRIMARY,
                pressed,
                modifiers: NONE,
            };
            events.extend([egui::Event::PointerMoved(pos), press(true), press(false)]);
        }
        for frame in events.chunks(at_once) {
            for event in frame {
                window.harness.event(event.clone());
            }
            window.harness.step();
        }
        window.settle();
        let placed: Vec<_> = score(&window)
            .iter()
            .map(|(from, _, pitch)| (*from, *pitch))
            .collect();
        assert_eq!(placed, wanted, "событий за кадр: {at_once}");
    }
}

/// Нажали у самой границы двух строк и повели, всё одним кадром: тащат ту ноту, на которой нажали, хотя уже первые три точки пути лежат над соседней.
#[test]
fn a_drag_takes_the_note_it_was_pressed_on() {
    let mut window = window_with("Bell");
    for row in [0, 1] {
        let at = place(&window, 2.1, row);
        window.click_at(at, PRIMARY, NONE);
    }
    let (low, high) = (place(&window, 2.25, 0), place(&window, 2.25, 1));
    let from = Pos2::new(low.x, f32::midpoint(low.y, high.y) + 1.5);
    let over_neighbour = Pos2::new(from.x, from.y - 3.0);
    let to = Pos2::new(place(&window, 4.25, 0).x, from.y);
    window.harness.hover_at(from);
    window.settle();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers: NONE,
    };
    window.harness.input_mut().events.extend([
        button(from, true),
        egui::Event::PointerMoved(over_neighbour),
        egui::Event::PointerMoved(to),
        button(to, false),
    ]);
    window.harness.step();
    window.settle();
    assert_eq!(score(&window), [(4.0, 4.5, 60.0), (2.0, 2.5, 63.0)]);
}

/// Ноты выбраны, а щёлкнули по карточке библиотеки: Delete — о ней, и ноты целы.
#[test]
fn a_click_on_a_card_takes_delete_from_the_notes() {
    let mut window = window_with("Bell");
    let at = place(&window, 2.1, 0);
    for _ in 0..2 {
        window.click_at(at, PRIMARY, NONE);
    }
    let before = score(&window);
    assert_eq!(window.app().state.timeline.notes.selected().len(), 1);
    window.app().state.library.select_tab(LibraryTab::Media);
    window.settle();
    let cards = window.harness.get_all_by_label_contains("talk.mp4");
    let cards = cards.map(|node| node.rect().center());
    let card = cards.min_by(|one, two| one.y.total_cmp(&two.y)).unwrap();
    window.click_at(card, PRIMARY, NONE);
    window.press(NONE, Key::Delete);
    assert_eq!(score(&window), before);
}

/// Выбирали ноты, потом карточку, потом с Shift ещё одну ноту: выбрана она одна, а прежние целы. Подряд Shift набор продолжает.
#[test]
fn shift_after_a_break_starts_new_notes() {
    for has_break in [false, true] {
        let mut window = window_with("Bell");
        let at = [0.1, 4.1].map(|quarter| place(&window, quarter, 1));
        for at in at {
            window.click_at(at, PRIMARY, NONE);
        }
        window.click_at(at[0], PRIMARY, NONE);
        if has_break {
            let source = window.app().document().media_sources()[0].id();
            window.app().state.choose_card(CardKey::Source(source));
            window.settle();
        }
        window.click_at(at[1], PRIMARY, Modifiers::SHIFT);
        window.press(NONE, Key::Delete);
        assert_eq!(notes(&window).len(), usize::from(has_break));
    }
}

/// Ноты выбраны, а сетки больше не видно: ушли в другой монтаж или спрятали таймлайн. Клавиши к невидимым нотам не относятся.
#[test]
fn notes_out_of_sight_are_not_edited() {
    let mut window = window_with("Bell");
    let at = place(&window, 2.1, 0);
    // Первый щелчок ставит ноту, второй её выбирает.
    for _ in 0..2 {
        window.click_at(at, PRIMARY, NONE);
    }
    let before = score(&window);
    assert_eq!(window.app().state.timeline.notes.selected().len(), 1);
    let context = window.harness.ctx.clone();
    let toggle = |window: &mut Window| {
        let panel = WorkspaceAction::TogglePanel(PanelId::Timeline);
        let app = window.app();
        app.apply_setting(SettingsAction::Workspace(panel), &context);
        window.settle();
    };
    let fold = |window: &mut Window| {
        let choices = &mut window.app().state.timeline.notes.choices;
        choices.open = !choices.open;
        window.settle();
    };
    let check = |window: &mut Window, way: &str, hide_or_show: &dyn Fn(&mut Window)| {
        hide_or_show(window);
        for key in [Key::ArrowUp, Key::ArrowRight] {
            window.press(NONE, key);
        }
        assert_eq!(score(window), before, "{way}");
        hide_or_show(window);
    };
    check(&mut window, "спрятанный таймлайн", &toggle);
    check(&mut window, "свёрнутая сетка", &fold);
    let wide = std::cell::Cell::new(true);
    let squeeze = |window: &mut Window| {
        wide.set(!wide.get());
        let height = if wide.get() { 780.0 } else { 420.0 };
        window.harness.set_size(egui::Vec2::new(1360.0, height));
        window.settle();
        let grid = window.harness.query_by_label("Draw notes here");
        assert_eq!(grid.is_some(), wide.get(), "{height}");
    };
    check(&mut window, "сетке не хватило места", &squeeze);

    let video = window.video(0);
    window
        .app()
        .apply_command(EditorCommand::Compound(CompoundEdit::Fold {
            clips: vec![video],
            links: LinkPolicy::IgnoreLinks,
            center: None,
        }));
    let graphic = window.app().state.selection().clips()[0];
    let clip = instrument_clip(&window).id();
    window.app().state.select_clip(clip);
    window.settle();
    window.click_at(at, PRIMARY, NONE);
    assert_eq!(window.app().state.timeline.notes.selected().len(), 1);
    let revision = window.app().controller.revision();
    // Клавишу жмут в следующем же кадре: сетка ещё не успела закрыться сама.
    window.app().open_compound_clip(graphic);
    window.harness.event(egui::Event::Key {
        key: Key::ArrowUp,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: NONE,
    });
    window.settle();
    window.press(Modifiers::CTRL, Key::D);
    window.press(NONE, Key::Delete);
    assert_eq!(window.app().controller.revision(), revision);
}

/// Нота, которую поставили щелчком или протянули, выбрана, и Delete убирает её. А следующий щелчок мимо ставит ещё одну: снимать выбор,
/// которого человек не делал, он не должен.
#[test]
fn delete_takes_the_note_just_placed_and_the_next_click_places_another() {
    let mut window = window_with("Bell");
    let clip = instrument_clip(&window).id();
    let at = [(1.2, 0), (3.2, 1)].map(|(quarter, row)| place(&window, quarter, row));
    window.click_at(at[0], PRIMARY, NONE);
    window.click_at(at[1], PRIMARY, NONE);
    let both = score(&window);
    assert_eq!(both.len(), 2, "второй щелчок только снял выбор");
    window.press(NONE, Key::Delete);
    assert_eq!(score(&window), both[..1]);
    let (from, to) = (place(&window, 4.1, 2), place(&window, 6.3, 2));
    drag(&mut window, from, to);
    assert_eq!(score(&window).len(), 2);
    window.press(NONE, Key::Delete);
    assert_eq!(score(&window), both[..1], "протянутая нота");
    assert!(window.app().document().clip(clip).is_some());

    // Ноту выбрали сами: щелчок мимо по-прежнему только снимает выбор.
    window.click_at(at[0], PRIMARY, NONE);
    window.click_at(at[1], PRIMARY, NONE);
    assert_eq!(score(&window), both[..1]);
}
