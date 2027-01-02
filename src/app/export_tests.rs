//! Экспорт от кнопки в шапке до сообщения о готовом файле. Кодирует управляемый исполнитель.
use super::acceptance_tests::{Interaction, labels};
use super::tests::text_center;
use super::*;
use super::{file_dialogs::FilePurpose, picker::FilePicker};
use crate::config::AppConfig;
use crate::engine::cache_kind::CacheKind;
use crate::export::{
    ExportAudio, ExportFormat, ExportPhase, ExportQuality, ExportRequest, RunEvent, Unimproved,
};
use crate::model::time::{Time, TimeRange};
use crate::project_file::AtomicProjectWriter;
use crate::test_support::TempDir;
use crate::ui::editor_request::RangeEdit;
use crate::ui::export::ExportUiAction;
use crate::ui::top_bar::TopBarAction;
use egui::{Context, Event};
use media_engine::{error::EngineError, export::IfTaken};
use std::path::{Path, PathBuf};

/// Приложение с открытым окном экспорта, которое предлагает файл в своей папке.
struct Stage {
    app: EditorApp,
    input: Interaction,
    folder: TempDir,
}

impl Stage {
    fn new() -> Self {
        let mut stage = Self {
            app: EditorApp::for_tests(AppConfig::default()),
            input: Interaction::new(),
            folder: TempDir::new("export-dialog"),
        };
        stage.app.gets_ready_to_export();
        stage.input.label(&mut stage.app, "Export");
        stage.app.export_ui.set_output(&stage.file());
        stage.app.export_ui.accept();
        stage
    }

    fn file(&self) -> PathBuf {
        self.folder.path().join("film.mp4")
    }

    fn press(&mut self, label: &str) {
        self.input.label(&mut self.app, label);
        self.app.waits_for_exports();
        self.input.settle(&mut self.app);
    }

    fn sees(&mut self, text: &str) -> bool {
        let output = self.input.settle(&mut self.app);
        labels(&output).iter().any(|label| label.contains(text))
    }

    fn send(&mut self, event: RunEvent) {
        self.app.fake_exports.send(event);
        self.app.waits_for_exports();
        self.input.settle(&mut self.app);
    }

    fn started(&self) -> usize {
        self.app.fake_exports.script().started.len()
    }

    /// Можно ли заменить файл, по последнему заданию.
    fn if_taken(&self) -> IfTaken {
        let script = self.app.fake_exports.script();
        script.started.last().unwrap().request().publishing.if_taken
    }

    /// Помощник уберёт за собой и уйдёт, как только его попросят.
    fn helper_leaves_when_told(&self) -> std::thread::JoinHandle<()> {
        let runner = self.app.fake_exports.clone();
        std::thread::spawn(move || {
            while runner.script().cancelled == 0 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            runner.send(RunEvent::Cancelled);
        })
    }

    fn phase(&self) -> ExportPhase {
        self.app.exports.queue().jobs()[0].phase().clone()
    }
}

#[test]
fn export_button_writes_the_montage_of_that_moment_and_reports_the_file() {
    let mut stage = Stage::new();
    let montage = stage.app.document().clone();
    stage.press("Export video");
    stage.send(RunEvent::Progress(0.42));
    assert!(stage.sees("Exporting · 42%"));
    // Правка после старта в файл не попадёт: у задачи свой снимок.
    let vertical = crate::model::settings::FrameSize::new(1080, 1920).unwrap();
    let edits = vec![crate::model::settings::SettingsEdit::FrameSize(vertical)];
    stage
        .app
        .apply_command(EditorCommand::EditProjectSettings { edits });
    assert_ne!(*stage.app.document(), montage);
    {
        let script = stage.app.fake_exports.script();
        assert_eq!(script.started.len(), 1);
        assert_eq!(*script.started[0].project(), montage);
        let request = script.started[0].request();
        assert_eq!(request.output, stage.file());
        assert_eq!(request.range.end(), montage.content_duration());
    }
    stage.send(RunEvent::Finished);
    assert_eq!(stage.phase(), ExportPhase::Succeeded);
    assert_eq!(
        stage.app.state.last_notice.as_deref(),
        Some("Exported film.mp4")
    );
}

/// Клип вышел в файл с шумом: человек видит это одной строкой у готового видео, а не узнаёт от зрителей.
#[test]
fn a_ready_video_names_the_clips_left_as_filmed() {
    let mut stage = Stage::new();
    stage.press("Export video");
    stage.send(RunEvent::Unimproved(vec![Unimproved {
        clip: 7,
        name: "Beach".to_owned(),
        lacks: vec![CacheKind::CleanFootage],
        is_from_former_video: false,
    }]));
    // Пока пишут, говорить о готовом рано.
    assert!(!stage.sees("Noise was left in “Beach”."));
    stage.send(RunEvent::Finished);
    assert!(stage.sees("Exported. Noise was left in “Beach”."));
    assert_eq!(
        stage.app.state.last_notice.as_deref(),
        Some("Exported film.mp4. Noise was left in “Beach”.")
    );
}

#[test]
fn existing_file_is_replaced_only_after_the_second_press() {
    let mut stage = Stage::new();
    std::fs::write(stage.file(), "прежний ролик").unwrap();
    stage.press("Export video");
    assert!(stage.sees("already exists"));
    assert_eq!(stage.started(), 0);
    stage.press("Export video");
    assert_eq!(stage.started(), 1);
    assert!(
        matches!(stage.if_taken(), IfTaken::ReplaceThis(_)),
        "человек согласился"
    );
}

/// Пока человек решал о первом имени, занялось и второе. Окно называет все имена, какие заняты сейчас, и заменяет только после ответа на этот самый список.
#[test]
fn every_taken_name_is_named_before_it_is_replaced() {
    let mut stage = Stage::new();
    let films = |stage: &Stage| {
        let montage = stage.app.document().clone();
        let films = ["one.mp4", "two.mp4"].map(|name| {
            let output = stage.folder.path().join(name);
            request_of(&montage, output)
        });
        films.to_vec()
    };
    let ask = |stage: &mut Stage| {
        let films = films(stage);
        stage.app.start_export(films);
        stage.app.waits_for_exports();
        stage.input.settle(&mut stage.app);
    };
    std::fs::write(stage.folder.path().join("one.mp4"), "первый").unwrap();
    ask(&mut stage);
    assert!(stage.sees("one.mp4 already exists"));
    std::fs::write(stage.folder.path().join("two.mp4"), "второй").unwrap();
    ask(&mut stage);
    assert_eq!(stage.started(), 0);
    assert!(stage.sees("one.mp4, two.mp4"), "названы все");
    ask(&mut stage);
    assert_eq!(stage.started(), 1);
}

/// На месте согласованного файла оказался другой: повтор спрашивает о нём и только потом заменяет.
#[test]
fn a_retry_asks_about_another_file_in_the_same_place() {
    let mut stage = Stage::new();
    std::fs::write(stage.file(), "прежний ролик").unwrap();
    stage.press("Export video");
    stage.press("Export video");
    stage.send(RunEvent::Failed("The disk is full.".to_owned().into()));
    std::fs::write(stage.file(), "чужой ролик, и он длиннее").unwrap();
    stage.press("Retry");
    assert_eq!(stage.started(), 1);
    assert!(stage.sees("film.mp4 already exists"));
    stage.press("Retry");
    assert_eq!(stage.started(), 2);
}

/// Серию заказали, а проверить её ещё не успели: в списке пусто, но это уже работа. О ней спрашивают, и останавливают её вместе с остальными.
#[test]
fn closing_asks_about_an_order_that_is_still_checked() {
    let mut stage = Stage::new();
    stage.app.asked_export = Some(export_desk::AskedExport::still_checked());
    stage.app.request_close();
    assert!(stage.sees("Export is still running"));
    stage.press("Stop and Close");
    assert!(closes(&mut stage));
    assert!(stage.app.asked_export.is_none());
}

/// Окно было свёрнуто, пока серия шла. Последнее видео удалось, но о том, что не вышло первое, человек узнаёт всё равно: итог ждёт, пока он откроет список.
#[test]
fn a_failure_in_a_series_waits_for_the_person() {
    let mut stage = Stage::new();
    stage.press("Close");
    let montage = stage.app.document().clone();
    let films = ["one.mp4", "two.mp4", "three.mp4"].map(|name| {
        let output = stage.folder.path().join(name);
        request_of(&montage, output)
    });
    stage.app.start_export(films.into());
    let why = "The disk is full.".to_owned();
    for event in [
        RunEvent::Failed(why.into()),
        RunEvent::Finished,
        RunEvent::Finished,
    ] {
        stage.app.waits_for_exports();
        stage.app.fake_exports.send(event);
    }
    stage.app.waits_for_exports();
    let told = |stage: &Stage| stage.app.state.last_notice.clone().unwrap_or_default();
    stage.input.settle(&mut stage.app);
    assert!(told(&stage).contains("2 of 3"), "{}", told(&stage));
    assert!(told(&stage).contains("one.mp4: The disk is full."));
    // Другое сообщение его закрывает, но не вытесняет, и само оно не гаснет.
    stage.app.state.notify("Copied");
    for _ in 0..600 {
        stage.input.frame(&mut stage.app, Vec::new());
    }
    assert!(told(&stage).contains("one.mp4: The disk is full."));
    stage.input.label(&mut stage.app, "Export");
    // Новые видео сверху, и строка первого — за краем списка. Сообщение гаснет, когда до неё дошли.
    assert!(told(&stage).contains("one.mp4: The disk is full."));
    let output = stage.input.settle(&mut stage.app);
    let list = text_center(&output.shapes, "two.mp4").unwrap();
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::Vec2::new(0.0, -400.0),
        phase: egui::TouchPhase::Move,
        modifiers: Default::default(),
    };
    let input = vec![Event::PointerMoved(list), wheel];
    stage.input.frame(&mut stage.app, input);
    for _ in 0..600 {
        stage.input.frame(&mut stage.app, Vec::new());
    }
    assert_eq!(told(&stage), "");
}

/// Окно закрывает система: ни экспорта, ни его помощника после окна не остаётся. Помощника дожидаются — он убирает недописанное.
#[test]
fn an_ending_window_leaves_no_export_behind() {
    let mut stage = Stage::new();
    stage.press("Export video");
    assert_eq!(stage.started(), 1);
    let leaving = stage.helper_leaves_when_told();
    assert_eq!(stage.app.end_by_system(), Farewell::Done);
    assert_eq!(stage.phase(), ExportPhase::Cancelled, "помощник уже ушёл");
    leaving.join().unwrap();
}

/// Просьба вывести весь монтаж в этот файл, какой её соберёт нетронутая форма.
fn request_of(montage: &crate::model::project::Project, output: PathBuf) -> ExportRequest {
    ExportRequest {
        output,
        publishing: Default::default(),
        range: TimeRange::new(Time::ZERO, montage.content_duration()).unwrap(),
        frame_size: montage.settings().material_frame(),
        frame_rate: montage.settings().frame_rate(),
        format: ExportFormat::ALL[0],
        quality: ExportQuality::Standard,
        audio: ExportAudio::Include,
        spare: Default::default(),
        row: None,
        frame: None,
    }
}

/// Окно выбора файла, где всегда выбирают одно и то же.
struct VideoPicker(PathBuf);

impl FilePicker for VideoPicker {
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        None
    }
    fn pick_project_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    fn pick_media_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn pick_lut_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_font_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_video_to_save(&self, _: &Path) -> Option<PathBuf> {
        Some(self.0.clone())
    }
    fn pick_subtitles_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
}

/// В системном окне выбрали имя, и к нажатию Export под ним лежит не то, на что соглашались: сначала спросят. А тот самый файл, о котором системное окно спросило само, заменяют
/// без второго вопроса.
#[test]
fn a_consent_of_the_dialog_is_about_what_lay_there() {
    for (was_there, is_changed) in [(true, false), (true, true), (false, true)] {
        let mut stage = Stage::new();
        let picker = Box::new(VideoPicker(stage.file()));
        stage
            .app
            .attach_save_flow(Box::new(AtomicProjectWriter::new()), picker);
        if was_there {
            std::fs::write(stage.file(), "прежний ролик").unwrap();
        }
        let suggested = stage.file();
        stage
            .app
            .ask_for_file(FilePurpose::ExportVideo { suggested });
        if is_changed {
            std::fs::write(stage.file(), "чужой ролик, и он длиннее").unwrap();
        }
        stage.press("Export video");
        assert_eq!(stage.started(), usize::from(!is_changed));
        if is_changed {
            // О прежнем файле системное окно уже спросило, и под тем же именем теперь другой. А о появившемся не спрашивал никто.
            assert!(stage.sees(if was_there {
                "has changed since you were asked"
            } else {
                "already exists"
            }));
            // Теперь человек о нём знает и соглашается явно.
            stage.press("Export video");
        }
        assert_eq!(stage.started(), 1);
        assert!(matches!(stage.if_taken(), IfTaken::ReplaceThis(_)));
    }
}

/// Файла при нажатии не было, и о замене никто не спрашивал. Появился он позже — его не тронут, а человеку скажут словами.
#[test]
fn a_file_that_appeared_after_the_press_is_left_alone() {
    let mut stage = Stage::new();
    stage.press("Export video");
    assert_eq!(stage.if_taken(), IfTaken::Refuse);
    std::fs::write(stage.file(), "чужой ролик").unwrap();
    let error = EngineError::PlaceTaken(stage.file());
    stage.send(RunEvent::Failed((&error).into()));
    assert!(stage.sees("Another film.mp4 appeared in the folder meanwhile"));
    // Повтор того же задания согласием не становится.
    stage.press("Retry");
    assert_eq!(stage.started(), 1);
    assert!(stage.sees("already exists"));
}

/// Окно свернули сразу после нажатия: кадров ему никто не заказывает. Набор всё равно выводится до конца, а в чёрном ящике и в списке он есть.
#[test]
fn a_series_is_written_while_nobody_draws_the_window() {
    let mut stage = Stage::new();
    let first = stage.app.exports.queue().jobs().len();
    assert_eq!(first, 0);
    let montage = stage.app.document().clone();
    let films = ["one.mp4", "two.mp4", "three.mp4"].map(|name| {
        let output = stage.folder.path().join(name);
        request_of(&montage, output)
    });
    stage.app.start_export(films.into());
    for count in 1..=3 {
        stage.app.waits_for_exports();
        assert_eq!(stage.started(), count);
        stage.app.fake_exports.send(RunEvent::Finished);
    }
    stage.app.waits_for_exports();
    let queue = stage.app.exports.queue();
    let phases: Vec<_> = queue.jobs().iter().map(|job| job.phase().clone()).collect();
    assert_eq!(phases, vec![ExportPhase::Succeeded; 3]);
}

/// Файла монтажа нет на месте. Об этом говорят сразу и по имени, а не после очереди, и в списке ничего не появляется.
#[test]
fn a_lost_file_is_named_before_anything_starts() {
    let mut stage = Stage::new();
    let demo = crate::model::fixtures::Fixture::default_fixture().into_project();
    let lost = demo
        .media_sources()
        .iter()
        .next()
        .unwrap()
        .name()
        .to_owned();
    let origin = crate::editor::DocumentOrigin::New;
    stage.app.replace_document(demo, origin);
    stage.press("Export video");
    assert!(stage.sees("Missing files: "));
    assert!(stage.sees(&lost));
    assert_eq!(stage.started(), 0);
    assert!(stage.app.exports.queue().jobs().is_empty());
}

/// Двойной щелчок по кнопке — одна просьба: иначе второй ролик пожаловался бы, что файл уже пишет первый.
#[test]
fn a_double_press_is_one_export() {
    let mut stage = Stage::new();
    let montage = stage.app.document().clone();
    for _ in 0..2 {
        let film = request_of(&montage, stage.file());
        stage.app.start_export(vec![film]);
    }
    stage.app.waits_for_exports();
    stage.input.settle(&mut stage.app);
    assert_eq!(stage.app.exports.queue().jobs().len(), 1);
    assert!(!stage.sees("already being exported"));
}

/// Формат кадра удалили, пока окно открыто: ничего не заказывают и не выводят вместо него основной, а говорят словами.
#[test]
fn a_deleted_frame_format_is_refused_with_words() {
    let mut stage = Stage::new();
    let montage = stage.app.document().clone();
    let mut film = request_of(&montage, stage.file());
    film.frame = property::Id::new("format-999");
    assert!(film.frame.is_some());
    stage.app.start_export(vec![film]);
    stage.app.waits_for_exports();
    assert!(stage.sees("The chosen frame format no longer exists"));
    assert_eq!(stage.started(), 0);
    assert!(stage.app.exports.queue().jobs().is_empty());
    // Следующее нажатие берёт кадры, которые есть.
    stage.press("Export video");
    assert_eq!(stage.started(), 1);
}

/// Видео из середины набора отменили, пока оно ждало. Строка остаётся, соседи идут дальше, а повтор ставит его в конец.
#[test]
fn a_waiting_video_is_cancelled_and_repeated() {
    let mut stage = Stage::new();
    let montage = stage.app.document().clone();
    let films = ["one.mp4", "two.mp4", "three.mp4"].map(|name| {
        let output = stage.folder.path().join(name);
        request_of(&montage, output)
    });
    stage.app.start_export(films.into());
    stage.app.waits_for_exports();
    let second = stage.app.exports.queue().jobs()[1].id();
    let actions = vec![ExportUiAction::CancelExport(second)];
    stage.app.apply_export_actions(actions);
    let phase = |stage: &Stage| stage.app.exports.queue().jobs()[1].phase().clone();
    assert_eq!(phase(&stage), ExportPhase::Cancelled);
    assert_eq!(
        stage.app.engine_ports.export_job(second),
        None,
        "в ядре тоже"
    );
    stage.send(RunEvent::Finished);
    let actions = vec![ExportUiAction::RetryExport(second)];
    stage.app.apply_export_actions(actions);
    stage.app.waits_for_exports();
    stage.send(RunEvent::Finished);
    stage.send(RunEvent::Finished);
    let files: Vec<_> = {
        let script = stage.app.fake_exports.script();
        let files = script
            .started
            .iter()
            .map(|own| own.request().output.clone());
        files
            .map(|file| file.file_name().unwrap().to_owned())
            .collect()
    };
    assert_eq!(files, ["one.mp4", "three.mp4", "two.mp4"]);
    assert_eq!(phase(&stage), ExportPhase::Succeeded);
}

#[test]
fn failure_shows_the_reason_and_retry_starts_again() {
    let mut stage = Stage::new();
    stage.press("Export video");
    stage.send(RunEvent::Failed("The disk is full.".to_owned().into()));
    assert!(stage.sees("Failed. The disk is full."));
    stage.press("Retry");
    assert_eq!(stage.started(), 2);
    assert_eq!(stage.phase(), ExportPhase::Running { progress: 0.0 });
}

/// Помощник сообщает об отказе движка кодом: слова к нему подбирает окно.
#[test]
fn an_engine_refusal_of_the_helper_is_shown_in_words() {
    let mut stage = Stage::new();
    stage.press("Export video");
    let error = EngineError::Decode {
        path: "/films/intro.mov".into(),
        reason: "moov atom not found".to_owned(),
    };
    stage.send(RunEvent::Failed((&error).into()));
    assert!(stage.sees("Failed. Cannot decode intro.mov"));
    assert_eq!(
        stage.app.state.last_notice.as_deref(),
        Some("Export of film.mp4 failed. Cannot decode intro.mov")
    );
}

#[test]
fn export_survives_opening_another_project() {
    let mut stage = Stage::new();
    stage.press("Export video");
    stage.app.replace_document(
        crate::model::project::Project::new(Default::default()),
        crate::editor::DocumentOrigin::New,
    );
    stage.send(RunEvent::Finished);
    assert_eq!(stage.phase(), ExportPhase::Succeeded);
}

#[test]
fn selected_range_is_offered_for_export() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let second = |value| crate::model::time::Time::try_from_secs_f64(value).unwrap();
    for (at, edit) in [(1.0, RangeEdit::SetStart), (2.5, RangeEdit::SetEnd)] {
        app.apply_transport_action(crate::state::player::TransportAction::Seek(second(at)));
        app.edit_range(edit);
    }
    let selected = app.selected_range().unwrap();
    app.apply_top_bar_actions(vec![TopBarAction::OpenExport], &Context::default());
    app.export_ui.set_output(Path::new("/tmp/film.mp4"));
    let mut input = Interaction::new();
    let shown = labels(&input.settle(&mut app));
    let start = format!("{:.3}", selected.start().as_secs_f64());
    let end = format!("{:.3}", selected.end().as_secs_f64());
    assert!(
        shown.contains(&start) && shown.contains(&end),
        "нет {start} и {end}: {shown:?}"
    );
}

/// Дошло ли окно до закрытия. Команду могли отправить ещё во время щелчка,
/// поэтому смотрим на состояние, а не ищем кадр с командой.
fn closes(stage: &mut Stage) -> bool {
    for _ in 0..5 {
        stage.input.frame(&mut stage.app, Vec::new());
    }
    stage.app.close == close::CloseState::Complete
}

#[test]
fn closing_during_export_asks_first_and_stops_only_when_told() {
    let mut stage = Stage::new();
    stage.press("Export video");
    stage.app.request_close();
    assert!(!closes(&mut stage), "экспорт пропал без вопроса");
    stage.press("Keep Exporting");
    assert!(!closes(&mut stage));
    assert!(!stage.sees("Export is still running"));
    assert_eq!(stage.phase(), ExportPhase::Running { progress: 0.0 });

    stage.app.request_close();
    let leaving = stage.helper_leaves_when_told();
    stage.press("Stop and Close");
    assert!(closes(&mut stage));
    assert_eq!(stage.phase(), ExportPhase::Cancelled, "помощник уже ушёл");
    leaving.join().unwrap();
}

#[test]
fn export_that_finished_during_the_question_leaves_the_window_open() {
    let mut stage = Stage::new();
    stage.press("Export video");
    stage.app.request_close();
    assert!(stage.sees("Export is still running"));
    stage.send(RunEvent::Finished);
    assert!(!stage.sees("Export is still running"));
    assert!(!closes(&mut stage));
    // Терять больше нечего: повторная просьба закрывает сразу.
    stage.app.request_close();
    assert!(closes(&mut stage));
}

#[test]
fn unsaved_changes_are_asked_about_after_the_export() {
    let mut stage = Stage::new();
    stage.press("Export video");
    let size = crate::model::settings::FrameSize::new(1080, 1920).unwrap();
    let edits = vec![crate::model::settings::SettingsEdit::FrameSize(size)];
    stage
        .app
        .apply_command(EditorCommand::EditProjectSettings { edits });
    stage.press("Close");
    stage.app.request_close();
    stage.press("Stop and Close");
    assert!(stage.sees("Save changes?"));
    // Передумал: и окно, и экспорт на месте.
    stage.press("Cancel");
    assert!(!closes(&mut stage));
    assert_eq!(stage.phase(), ExportPhase::Running { progress: 0.0 });
    assert_eq!(stage.app.fake_exports.script().cancelled, 0);
}

#[test]
fn a_click_past_the_dialog_keeps_what_was_typed() {
    let mut stage = Stage::new();
    stage.input.click(&mut stage.app, egui::Pos2::new(5.0, 5.0));
    assert!(stage.sees("Export video"), "окно закрылось от промаха");
    stage.press("Close");
    assert!(!stage.sees("Export video"));
}

/// Чем человек занимался, пока его спрашивали о занятом имени.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Нажал Export: форма выводит в `form.mp4`.
    Export,
    /// Нажал Retry у прежнего видео, `listed.mp4`.
    Retry,
    /// Файл на месте формы подменили.
    FormChanges,
    /// То же о прежнем видео.
    ListedChanges,
}

/// Согласие — это ответ на показанный вопрос. Заменить можно только тот файл и той кнопкой, о которых спросили последними; всё, что случилось между ними, спрашивает заново. Перебраны
/// все последовательности из трёх шагов.
#[test]
fn a_consent_answers_only_the_question_on_the_screen() {
    use Step::{Export, FormChanges, ListedChanges, Retry};
    let steps = [Export, Retry, FormChanges, ListedChanges];
    let mut stage = Stage::new();
    let mut changes = 0;
    for number in 0..steps.len().pow(3) {
        let way = [number / 16, number / 4 % 4, number % 4].map(|step| steps[step]);
        if !matches!(way[2], Export | Retry) {
            // Последний шаг ничего не заменит.
            continue;
        }
        follows(&mut stage, way, &mut changes);
    }
}

fn follows(stage: &mut Stage, way: [Step; 3], changes: &mut usize) {
    let place = |stage: &Stage, name: &str| stage.folder.path().join(name);
    let (form, listed) = (place(stage, "form.mp4"), place(stage, "listed.mp4"));
    for file in [&form, &listed] {
        let _ = std::fs::remove_file(file);
    }
    let settle = |stage: &mut Stage| {
        stage.app.waits_for_exports();
        stage.input.settle(&mut stage.app);
    };
    let fail = |stage: &mut Stage| stage.send(RunEvent::Failed("no memory".to_owned().into()));
    let montage = stage.app.document().clone();
    let order = |place: &PathBuf| vec![request_of(&montage, place.clone())];
    // Прежнее видео сорвалось, когда место ещё было свободно.
    stage.app.start_export(order(&listed));
    settle(stage);
    fail(stage);
    let export = stage.app.exports.queue().jobs().last().unwrap().id();
    let write = |place: &PathBuf, changes: &mut usize| {
        *changes += 1;
        std::fs::write(place, format!("чужое {changes}")).unwrap();
    };
    write(&form, changes);
    write(&listed, changes);
    // О чём спросили последним, и не сменился ли с тех пор этот файл.
    let mut question = None;
    for step in way {
        let started = stage.started();
        match step {
            Step::FormChanges => write(&form, changes),
            Step::ListedChanges => write(&listed, changes),
            Step::Export => stage.app.start_export(order(&form)),
            Step::Retry => stage.app.retry_export(export),
        }
        settle(stage);
        if step == Step::FormChanges && question == Some(Step::Export)
            || step == Step::ListedChanges && question == Some(Step::Retry)
        {
            question = None;
        }
        if !matches!(step, Step::Export | Step::Retry) {
            continue;
        }
        let is_answer = question == Some(step);
        assert_eq!(
            stage.started() > started,
            is_answer,
            "{way:?}, шаг {step:?}"
        );
        if is_answer {
            fail(stage);
            return;
        }
        question = Some(step);
        let name = if step == Step::Export {
            "form.mp4"
        } else {
            "listed.mp4"
        };
        assert!(stage.sees(name), "{way:?}");
    }
}

/// Видео не вышло, а его строка осталась за краем списка: список открыт, но человек её не видел. Итог ждёт дальше.
#[test]
fn an_outcome_out_of_sight_is_not_seen() {
    let mut stage = Stage::new();
    let montage = stage.app.document().clone();
    let films = (0..8).map(|number| {
        let output = stage.folder.path().join(format!("{number}.mp4"));
        request_of(&montage, output)
    });
    stage.app.start_export(films.collect());
    let why = "The disk is full.".to_owned();
    stage.app.waits_for_exports();
    stage.app.fake_exports.send(RunEvent::Failed(why.into()));
    for _ in 1..8 {
        stage.app.waits_for_exports();
        stage.app.fake_exports.send(RunEvent::Finished);
    }
    stage.app.waits_for_exports();
    stage.input.settle(&mut stage.app);
    stage.press("Close");
    for _ in 0..600 {
        stage.input.frame(&mut stage.app, Vec::new());
    }
    let told = stage.app.state.last_notice.clone().unwrap_or_default();
    assert!(told.contains("0.mp4: The disk is full."), "{told}");
}

/// Список открыт, а окно свёрнуто: кадры рисуют, но никто их не видит.
#[test]
fn an_outcome_in_a_hidden_window_is_not_seen() {
    let mut stage = Stage::new();
    stage.press("Export video");
    stage.input.is_hidden = true;
    stage.send(RunEvent::Failed("The disk is full.".to_owned().into()));
    for _ in 0..600 {
        stage.input.frame(&mut stage.app, Vec::new());
    }
    let told = |stage: &Stage| stage.app.state.last_notice.clone().unwrap_or_default();
    assert!(
        told(&stage).contains("The disk is full."),
        "{}",
        told(&stage)
    );
    stage.input.is_hidden = false;
    for _ in 0..600 {
        stage.input.frame(&mut stage.app, Vec::new());
    }
    assert_eq!(told(&stage), "", "строка видео была перед глазами");
}

/// Спросили о файле, а его тем временем переписали. Второй вопрос говорит об этом прямо: тот же самый текст выглядел бы так, будто кнопка не сработала.
#[test]
fn a_file_changed_after_the_question_is_named_as_changed() {
    let mut stage = Stage::new();
    std::fs::write(stage.file(), "первое").unwrap();
    stage.press("Export video");
    assert!(stage.sees("film.mp4 already exists. Export again to replace it."));
    std::fs::write(stage.file(), "совсем другое").unwrap();
    stage.press("Export video");
    assert_eq!(stage.started(), 0);
    assert!(stage.sees(
        "film.mp4 has changed since you were asked about it. Export again to replace the new file."
    ));
    stage.press("Export video");
    assert_eq!(stage.started(), 1);
}

/// Закрыли окно и открыли снова: предлагают выбранное, а не прежнее имя проекта. А другой проект начинает со своего.
#[test]
fn a_reopened_dialog_offers_what_was_chosen() {
    let mut stage = Stage::new();
    let reopen = |stage: &mut Stage| {
        stage.press("Close");
        stage.input.label(&mut stage.app, "Export");
        stage.app.export_ui.told().unwrap().path.unwrap()
    };
    let chosen = stage.app.export_ui.told().unwrap().path.unwrap();
    assert_eq!(reopen(&mut stage), chosen);
    let twin = stage.app.document().clone();
    stage.app.replace_document(twin, DocumentOrigin::New);
    let offered = reopen(&mut stage);
    assert!(
        !offered.contains(stage.folder.path().to_str().unwrap()),
        "{offered}"
    );
}
