//! Монтаж по тексту мышью и клавишами: вырезать слова, вернуть, исправить.
use crate::{
    app::{
        editing_tests::{PRIMARY, Window, seconds},
        sound_tests::add_sound,
        transcript_tests::{say, window},
    },
    editor::EditorCommand,
    model::{
        project::{ClipContent, GapPolicy, TrackKind},
        time::TimeRange,
    },
    workspace::PanelId,
};
use egui::{Event, FontId, Key, Modifiers, Pos2};
use egui_kittest::kittest::Queryable as _;
use media_engine::transcript::SpeechProgress;
use model_store::Presence;

const FIRST: &str = "раз два три четыре";
const SECOND: &str = "пять шесть";

/// Окно, где речь услышана: слова первой фразы по полсекунды с первой секунды, второй — по
/// секунде с пятой. Пауз между словами нет.
fn heard() -> Window {
    let (mut window, speech, _) = window(Presence::Ready);
    window.click("Transcribe");
    say(&speech, &[(FIRST, 1.0), (SECOND, 5.0)]);
    speech.state().progress = Some(SpeechProgress::Ready);
    window.settle();
    window
}

/// Где на экране середина слова `word` во фразе `line`.
fn place_of(window: &Window, line: &str, word: &str) -> Pos2 {
    // Готовый субтитр подписан тем же текстом, но стоит правее, на таймлайне.
    let rows = window.harness.get_all_by_label(line).map(|row| row.rect());
    let row = rows.min_by(|one, other| one.left().total_cmp(&other.left()));
    let row = row.unwrap();
    let width = |text: &str| {
        let font = FontId::proportional(13.0);
        let color = egui::Color32::WHITE;
        let layout = |fonts: &mut egui::epaint::FontsView<'_>| {
            fonts.layout_no_wrap(text.to_owned(), font, color).size().x
        };
        window.harness.ctx.fonts_mut(layout)
    };
    let before = &line[..line.find(word).unwrap()];
    let x = width(before) + width(word) / 2.0;
    Pos2::new(row.left() + 58.0 + x, row.center().y)
}

fn click_word(window: &mut Window, line: &str, word: &str, modifiers: Modifiers) {
    let at = place_of(window, line, word);
    window.click_at(at, PRIMARY, modifiers);
    // Следующий щелчок не должен стать двойным.
    window.settle();
}

fn drag_words(window: &mut Window, from: Pos2, to: Pos2) {
    window.harness.hover_at(from);
    window.harness.step();
    window.harness.drag_at(from);
    window.harness.step();
    for share in [0.3, 0.7, 1.0] {
        window.harness.hover_at(from + (to - from) * share);
        window.harness.step();
    }
    window.harness.drop_at(to);
    window.settle();
}

fn is_shown(window: &Window, text: &str) -> bool {
    window
        .harness
        .query_all_by_label_contains(text)
        .next()
        .is_some()
}

fn captions(window: &Window) -> Vec<String> {
    let clips = window.clips(TrackKind::Text).into_iter();
    let text = |clip: &crate::model::project::Clip| match clip.content() {
        ClipContent::Text { text } => text.clone(),
        _ => panic!("на дорожке текста не текст"),
    };
    clips.map(text).collect()
}

fn undo(window: &mut Window) {
    window.press(Modifiers::CTRL, Key::Z);
}

/// Весь путь: слова выделили протяжкой, Delete убрал их вместе с картинкой, вычеркнутое
/// вернули щелчком. Музыка играет дальше целой.
#[test]
fn words_are_cut_and_restored_with_the_mouse() {
    let mut window = heard();
    let music = add_sound(&mut window, "/media/song.mp3");
    let song = |window: &mut Window| {
        let document = window.app().document();
        let clips = document.track(music).unwrap().clips().iter();
        let spans = clips.map(|clip| (clip.start().as_secs_f64(), clip.end().as_secs_f64()));
        spans.collect::<Vec<_>>()
    };
    let (from, to) = (
        place_of(&window, FIRST, "два"),
        place_of(&window, FIRST, "три"),
    );
    drag_words(&mut window, from, to);
    assert!(is_shown(&window, "2 words · 1.0 s"));
    assert!(is_shown(&window, "Keep music"));
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(window.spans(TrackKind::Video), [(0.0, 1.5), (1.5, 7.0)]);
    assert_eq!(song(&mut window), [(0.0, 12.0)]);
    let playhead = window.app().state.player.playhead();
    assert_eq!(playhead, seconds(1.5));
    assert!(!is_shown(&window, "2 words"), "выделение снято");

    // Фраза осталась на виду целиком, и щелчок по вычеркнутому берёт весь кусок.
    click_word(&mut window, FIRST, "три", Modifiers::NONE);
    assert!(is_shown(&window, "2 words · 1.0 s"));
    assert!(window.harness.query_by_label("Cut").is_none());
    window.click("Restore");
    assert_eq!(window.spans(TrackKind::Video), [(0.0, 8.0)]);
    assert_eq!(song(&mut window), [(0.0, 12.0)]);
    undo(&mut window);
    assert_eq!(window.spans(TrackKind::Video), [(0.0, 1.5), (1.5, 7.0)]);
    undo(&mut window);
    assert_eq!(window.spans(TrackKind::Video), [(0.0, 8.0)]);
}

/// С выключенным переключателем музыка режется вместе со всем и так же возвращается.
#[test]
fn music_is_cut_too_when_asked() {
    let mut window = heard();
    let music = add_sound(&mut window, "/media/song.mp3");
    let pieces = |window: &mut Window| {
        let document = window.app().document();
        document.track(music).unwrap().clips().len()
    };
    click_word(&mut window, SECOND, "пять", Modifiers::NONE);
    window.click("Keep music");
    assert!(!window.app().workspace.settings().keep_music);
    window.click("Cut");
    assert_eq!(window.spans(TrackKind::Video), [(0.0, 5.0), (5.0, 7.0)]);
    assert_eq!(pieces(&mut window), 2);
    click_word(&mut window, SECOND, "пять", Modifiers::NONE);
    // Музыка вырезана вместе со словом — вместе и возвращается, иначе она разошлась бы с картинкой.
    window.click("Keep music");
    window.click("Restore");
    assert_eq!(window.spans(TrackKind::Video), [(0.0, 8.0)]);
    assert_eq!(pieces(&mut window), 1);
}

/// Вырезанное лезвием в тексте видно так же, как вырезанное по тексту.
#[test]
fn a_blade_cut_is_crossed_out_and_can_be_restored() {
    let mut window = heard();
    for at in [1.5, 2.5] {
        window.seek(at);
        window.press(Modifiers::CTRL, Key::B);
    }
    let middle = window.video(1);
    window.app().state.select_clip(middle);
    window
        .app()
        .delete_chosen(crate::model::project::GapPolicy::Close);
    window.settle();
    assert_eq!(window.spans(TrackKind::Video), [(0.0, 1.5), (1.5, 7.0)]);
    click_word(&mut window, FIRST, "два", Modifiers::NONE);
    window.click("Restore");
    assert_eq!(window.spans(TrackKind::Video), [(0.0, 8.0)]);
}

/// Delete относится к последнему щелчку: слова остались выделены, но щёлкнули по клипу.
#[test]
fn delete_belongs_to_the_last_click() {
    let mut window = heard();
    click_word(&mut window, FIRST, "раз", Modifiers::NONE);
    click_word(&mut window, SECOND, "пять", Modifiers::SHIFT);
    assert!(is_shown(&window, "5 words"));
    let clip = window.point_at(4.0);
    window.click_at(clip, PRIMARY, Modifiers::NONE);
    window.press(Modifiers::NONE, Key::Delete);
    assert!(window.spans(TrackKind::Video).is_empty());
}

/// Выбирали слово, потом клип, потом с Shift другое слово: выбрано оно одно, а не всё между ними.
#[test]
fn shift_after_a_break_starts_new_words() {
    let mut window = heard();
    click_word(&mut window, FIRST, "раз", Modifiers::NONE);
    let clip = window.point_at(4.0);
    window.click_at(clip, PRIMARY, Modifiers::NONE);
    click_word(&mut window, SECOND, "пять", Modifiers::SHIFT);
    let span = window.app().state.speech_selection.span().unwrap();
    assert_eq!(span.anchor, span.head);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(window.spans(TrackKind::Video), [(0.0, 5.0), (5.0, 7.0)]);
}

/// Исправленное слово меняется в тексте и в готовых субтитрах одной правкой и переживает
/// новые субтитры.
#[test]
fn a_corrected_word_reaches_the_captions() {
    let mut window = heard();
    window.click("Create captions");
    window.harness.get_by_label_contains("Full phrases").click();
    window.settle();
    assert_eq!(captions(&window), [FIRST, SECOND]);
    click_word(&mut window, FIRST, "два", Modifiers::NONE);
    window.click("Correct");
    let type_in = |window: &mut Window, text: &str, key: Key| {
        window.harness.event(egui::Event::Text(text.into()));
        window.settle();
        window.press(Modifiers::NONE, key);
    };
    type_in(&mut window, "зря", Key::Escape);
    assert!(is_shown(&window, FIRST), "Escape ничего не меняет");
    let at = place_of(&window, FIRST, "два");
    // Кадр в тестах длится четверть секунды: щелчки двойного не успели бы друг за другом.
    let context = &window.harness.ctx;
    context.options_mut(|options| options.input_options.max_double_click_delay = 1.5);
    // Прошлый щелчок по этому слову — уже давний.
    for _ in 0..3 {
        window.settle();
    }
    for pressed in [true, false, true, false] {
        window.harness.event(egui::Event::PointerMoved(at));
        window.harness.event(egui::Event::PointerButton {
            pos: at,
            button: PRIMARY,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    window.settle();
    type_in(&mut window, "Двадцать", Key::Enter);
    let fixed = "раз Двадцать три четыре";
    assert!(is_shown(&window, fixed));
    assert_eq!(captions(&window), [fixed, SECOND]);
    undo(&mut window);
    assert_eq!(captions(&window), [FIRST, SECOND]);
    assert!(is_shown(&window, FIRST));
    window.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    window.click("Recreate captions");
    window.harness.get_by_label_contains("Full phrases").click();
    window.settle();
    assert_eq!(captions(&window), [fixed, SECOND]);
}

/// Слова уходят и из субтитров, а новые субтитры вырезанного не показывают.
#[test]
fn captions_do_not_show_what_was_cut() {
    let mut window = heard();
    window.click("Create captions");
    window.harness.get_by_label_contains("Full phrases").click();
    window.settle();
    click_word(&mut window, FIRST, "два", Modifiers::NONE);
    window.press(Modifiers::NONE, Key::Delete);
    let left = ["раз три четыре", SECOND];
    assert_eq!(captions(&window), left);
    window.click("Recreate captions");
    window.harness.get_by_label_contains("Full phrases").click();
    window.settle();
    assert_eq!(captions(&window), left);
}

/// В найденном соседние фразы скрыты: выделить их вслепую нельзя.
#[test]
fn a_search_never_selects_hidden_words() {
    let mut window = heard();
    click_word(&mut window, FIRST, "раз", Modifiers::NONE);
    window.app().state.library.query.search = "шесть".into();
    window.settle();
    click_word(&mut window, SECOND, "шесть", Modifiers::SHIFT);
    assert!(!is_shown(&window, "words ·"));
    click_word(&mut window, SECOND, "пять", Modifiers::NONE);
    click_word(&mut window, SECOND, "шесть", Modifiers::SHIFT);
    assert!(is_shown(&window, "2 words · 2.0 s"));
}

/// Плавная смена скорости ставит края клипов между кадрами. Разрез вплотную к такому краю не
/// оставляет обрезка, которого не видно.
#[test]
fn a_blade_beside_the_edge_leaves_no_sliver() {
    let mut window = Window::new();
    let clip = window.video(0);
    let half_a_frame = seconds(3.0 + 0.5 / 30.0);
    let links = crate::model::project::LinkPolicy::PreserveLinks;
    let split = crate::editor::EditorCommand::SplitClips {
        clips: vec![clip],
        at: half_a_frame,
        links,
    };
    window.app().controller.apply(split).unwrap();
    window.settle();
    window.seek(3.0);
    window.press(Modifiers::CTRL | Modifiers::SHIFT, Key::B);
    window.press(Modifiers::CTRL, Key::B);
    assert_eq!(window.clips(TrackKind::Video).len(), 2);
    window.seek(2.0);
    window.press(Modifiers::CTRL, Key::B);
    assert_eq!(window.clips(TrackKind::Video).len(), 3);
}

/// Слово выбрали, а потом начало монтажа укоротили. Режут там, где слово звучит теперь, — или не режут вовсе: библиотеку спрятали, и
/// выбранного на экране больше нет.
#[test]
fn a_word_is_never_cut_where_it_used_to_be() {
    for hides in [false, true] {
        // Речь расслышали раньше: пока на вкладку не смотрят, её текст не обновляют.
        let (mut window, speech, _) = window(Presence::Ready);
        say(&speech, &[(FIRST, 1.0), (SECOND, 5.0)]);
        window.settle();
        click_word(&mut window, FIRST, "три", Modifiers::NONE);
        if hides {
            window.app().workspace.toggle_panel(PanelId::Library);
            window.settle();
        }
        let ranges = vec![TimeRange::assume(seconds(0.0), seconds(0.5))];
        let command = EditorCommand::RemoveRanges {
            ranges,
            gap: GapPolicy::Close,
            spared: Vec::new(),
        };
        // Delete приходит в том же кадре, что и чужая правка: текст на экране ещё прежний.
        window.app().controller.apply(command).unwrap();
        window.app().sync_playback_plan();
        let before = window.app().document().clone();
        window.app().state.last_notice = None;
        window.harness.input_mut().events.push(Event::Key {
            key: Key::Delete,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        window.settle();
        assert!(*window.app().document() == before, "вырезано чужое место");
        assert!(window.app().state.last_notice.is_some(), "промолчали");
        if hides {
            window.app().workspace.toggle_panel(PanelId::Library);
            window.settle();
            window.press(Modifiers::NONE, Key::Delete);
            assert!(*window.app().document() == before, "цель вернулась сама");
        }
    }
}
