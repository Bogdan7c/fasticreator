//! Согласие — о том проекте и о той работе, которые видели, когда его давали. Пока оно идёт до дела, проект правят или открывают другой.
use super::*;
use crate::{
    model::{project::Project, settings::ProjectSettings},
    session::project::{Next, SafePlaces, slow_file::SlowFile},
};
use client::Client;
use std::sync::mpsc::{Receiver, channel};

/// Диалог, в котором место для проекта выберут, когда скажут.
struct PlaceLater(Mutex<Receiver<PathBuf>>);

impl FilePicker for PlaceLater {
    fn waits_for_human(&self) -> bool {
        true
    }
    fn pick_project_to_save(&self, _: &Path) -> Option<PathBuf> {
        self.0.lock().unwrap().recv().ok()
    }
    fn pick_project_to_open(&self) -> Option<PathBuf> {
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
        None
    }
    fn pick_subtitles_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
}

fn a_new_one() -> Next {
    Next::New(Box::new(Project::new(ProjectSettings::default())))
}

fn mark_by_hand(app: &mut EditorApp, seconds: f64) {
    let at = Time::try_from_secs_f64(seconds).unwrap();
    app.apply_actions(vec![EditorAction::Command(EditorCommand::AddMarker { at })]);
}

/// Чужая программа просит начать новый проект и бросить несохранённое. Просьба ждёт кадра окна, а человек за это время делает ещё одну
/// правку: согласие программы было не о ней.
#[test]
fn what_a_person_did_since_a_program_asked_is_not_thrown_away() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    mark(&helper, "1s").unwrap();
    bench.window.settle();
    let marks = bench.markers();
    let discard =
        |helper: &Client| json!({ "unsaved": "discard", "work": helper.situation().unwrap().work });
    let decided = discard(&helper);
    let refused = std::thread::scope(|scope| {
        let asking = scope.spawn(|| helper.act("project.new", decided));
        let until = Instant::now() + PATIENCE;
        let app = bench.window.app();
        while app.errands.waiting() == 0 {
            assert!(Instant::now() < until, "просьба до окна не дошла");
            std::thread::sleep(Duration::from_millis(1));
        }
        mark_by_hand(app, 7.0);
        while !asking.is_finished() {
            assert!(Instant::now() < until, "окно не ответило");
            bench.window.harness.step();
        }
        asking.join().unwrap()
    });
    assert_eq!(
        refused.unwrap_err().reason(),
        Some(reasons::PROJECT_UNSAVED)
    );
    assert_eq!(bench.markers(), marks + 1);
    // Посмотрев заново, программа знает и о ней.
    let decided = discard(&helper);
    bench.act(&helper, "project.new", decided).unwrap();
    assert_eq!(bench.markers(), 0);
}

/// Человек выбирал место для одного проекта, а открыт уже другой. Ответ диалога его не касается: в выбранный файл не ложится ничего.
#[test]
fn a_place_chosen_for_one_project_is_not_given_to_another() {
    let folder = TempDir::new("meanwhile-place");
    let path = folder.file("film.fcreator");
    std::fs::write(&path, "someone's work").unwrap();
    let mut window = Window::new();
    let app = window.app();
    let (choose, chosen) = channel();
    let picker = PlaceLater(Mutex::new(chosen));
    app.attach_save_flow(Box::new(AtomicProjectWriter::new()), Box::new(picker));
    mark_by_hand(app, 1.0);
    app.apply_file_choice(crate::ui::file_menu::FileMenuChoice::SaveAs);
    assert!(app.save.dialog_open());
    let parting = app.controller.host().parting_with_all();
    let coming = crate::session::project::coming(a_new_one(), parting);
    app.apply_save_events(&mut vec![coming]);
    mark_by_hand(app, 2.0);
    choose.send(path.clone()).unwrap();
    let until = Instant::now() + PATIENCE;
    while window.app().save.dialog_open() {
        assert!(Instant::now() < until, "диалог так и висит");
        window.harness.step();
    }
    window.settle();
    let app = window.app();
    assert_eq!(std::fs::read(&path).unwrap(), b"someone's work");
    assert_eq!(app.save.location(), None);
    assert!(app.controller.host().file_state() == protocol::FileState::Unsaved);
}

/// Человек решил открыть другой проект, согласившись бросить правки, а к тому мигу открыт уже не тот, о котором его спрашивали. О работе
/// нынешнего его спросят отдельно.
#[test]
fn a_person_is_asked_again_about_a_project_that_came_since() {
    let mut window = Window::new();
    let app = window.app();
    mark_by_hand(app, 1.0);
    let agreed = app.controller.host().parting_with_all();
    let late = crate::session::project::coming(a_new_one(), agreed);
    let coming = crate::session::project::coming(a_new_one(), agreed);
    app.apply_save_events(&mut vec![coming]);
    mark_by_hand(app, 2.0);
    app.apply_save_events(&mut vec![late]);
    assert_eq!(app.document().markers().len(), 1);
    assert_eq!(app.save.question(), Some(PendingIntent::NewProject));
}

/// Человек открывает проект с медленного диска. Правка чужой программы за это время пропала бы вместе с прежним проектом, поэтому её просят
/// подождать, а сменить проект самой ей не дают. Человек передумал — и всё идёт как шло.
#[test]
fn a_program_waits_while_the_person_opens_a_project() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    let film = SlowFile::at(bench.folder.file("Slow.fcreator"), Vec::new());
    let app = bench.window.app();
    let (controller, events) = (&mut app.controller, &mut app.save_events);
    app.save
        .request_open_file(film.path.clone(), controller, events);
    film.while_it_is_read(|| {
        bench.window.harness.step();
        let busy = Some(reasons::WINDOW_BUSY);
        assert_eq!(mark(&helper, "1s").unwrap_err().reason(), busy);
        let anew = bench.act(&helper, "project.new", json!({}));
        assert_eq!(anew.unwrap_err().reason(), busy);
        let app = bench.window.app();
        app.save.stop_opening(&mut app.save_events);
        bench.window.harness.step();
        mark(&helper, "1s").unwrap();
    });
    bench.window.settle();
    assert_eq!(bench.markers(), 1);
}

/// Программа открыла в живом окне другой проект, отложив работу человека копией. Сидящему за окном об этом говорят сразу, а спросят о копии при
/// следующем запуске: его самого в это время могло и не быть.
#[test]
fn a_person_is_told_where_a_program_put_their_work() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    let film = bench.saves_as(&helper, "Film.fcreator");
    let places = SafePlaces::within(bench.folder.path());
    bench.window.app().keep_copies_in(places.clone());
    mark_by_hand(bench.window.app(), 1.0);
    let marks = bench.markers();
    let input = json!({ "path": film, "unsaved": "keep_copy" });
    bench.act(&helper, "project.open", input).unwrap();
    bench.window.settle();
    assert_eq!(bench.markers(), marks - 1);
    let notice = bench.window.app().state.last_notice.clone().unwrap();
    assert!(notice.contains("kept as a copy"), "{notice}");
    let copies = places.untold(&[]);
    assert_eq!(copies.len(), 1);
    let kept = crate::project_file::load_document(&copies[0]).unwrap();
    assert_eq!(kept.document.markers().len(), marks);
}

/// То же с записью: программа пишет файл человека сама и только потом меняет проект.
#[test]
fn a_program_saves_the_persons_work_before_it_opens_another_project() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    let film = bench.saves_as(&helper, "Film.fcreator");
    mark_by_hand(bench.window.app(), 1.0);
    let marks = bench.markers();
    let input = json!({ "unsaved": "save" });
    bench.act(&helper, "project.new", input).unwrap();
    assert_eq!(bench.markers(), 0);
    let saved = crate::project_file::load_document(&film).unwrap();
    assert_eq!(saved.document.markers().len(), marks);
}
