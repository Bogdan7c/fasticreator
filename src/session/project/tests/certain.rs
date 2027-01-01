//! Копию убирает тот, кто проверил основания последним: после всякого ожидания и по той самой копии, которую держит. Пока ждали, файл с той же работой мог стать чужим, а на месте
//! копии мог оказаться проект.
use super::{copies::next_launch_after, offered::Survivor, *};
use crate::model::project::Project;
use document::project_file::encode;
use std::{fs, sync::Mutex};

const THEIRS: &[u8] = b"their work";

/// Диск, на котором в первый же раз, как дойдут до `when`, файл `film` подменит другая программа.
fn swaps(film: &Path, when: Step) -> impl Fn(Step, &Path) -> std::io::Result<()> + use<> {
    let (film, once) = (film.to_owned(), AtomicBool::new(false));
    move |step, _| {
        if step == when && !once.swap(true, Ordering::AcqRel) {
            fs::write(&film, THEIRS)?;
        }
        Ok(())
    }
}

/// Работа легла в файл, и пошли убирать копии прошлых запусков. Место с копией отвечало долго, и за это время файл подменили: вся работа осталась только в копии.
#[test]
fn a_place_that_answers_late_keeps_what_the_file_has_lost() {
    let desk = Desk::of_service();
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    let [first, _] = [1.0, 2.0].map(|second| next_launch_after(&desk, second));
    let film = desk.file("film.fcreator");
    desk.home
        .keep_copies_in(places.on_disk(|| PATIENCE, swaps(&film, Step::Sweep)));
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    assert_eq!(fs::read(&film).unwrap(), THEIRS);
    assert!(first.exists(), "убрали последнее, что было");
}

/// Записали и тут же начали новый проект, раньше, чем за прежним прибрали. Копии прошлых запусков уходят всё равно: позже о них спросили бы зря.
#[test]
fn the_line_is_cleared_even_when_the_project_is_gone() {
    let desk = Desk::of_service();
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    let chain = [1.0, 2.0, 3.0].map(|second| next_launch_after(&desk, second));
    let (host, home) = (desk.host.clone(), desk.home.clone());
    let once = AtomicBool::new(false);
    let starts_anew = move |step: Step, _: &Path| {
        if step == Step::Tidy && !once.swap(true, Ordering::AcqRel) {
            let blank = Next::New(Box::new(Project::new(Default::default())));
            home.replace(&host, blank, host.parting_with_all()).unwrap();
        }
        Ok(())
    };
    desk.home
        .keep_copies_in(places.on_disk(|| PATIENCE, starts_anew));
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    assert_eq!(desk.home.path(), None, "проект не сменили");
    let left: Vec<_> = chain.iter().filter(|copy| copy.exists()).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// То же со своей прежней копией: между проверкой файла и уборкой его подменили.
#[test]
fn our_own_copy_stays_when_the_file_is_lost_before_the_tidying() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    let places = SafePlaces::within(desk.folder.path());
    desk.home
        .keep_copies_in(places.on_disk(|| PATIENCE, swaps(&film, Step::Tidy)));
    desk.mark(1.0);
    let marks = desk.markers();
    let copy = desk.copy_is_due().unwrap();
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    assert_eq!(fs::read(&film).unwrap(), THEIRS);
    assert_eq!(markers_in(&copy), marks, "убрали последнее, что было");
}

/// Диск под файлом не говорит, надолго ли он. Прежние копии от такой записи не уходят, а новая копия в таком же месте надёжной не зовётся.
#[test]
fn a_place_of_unknown_lifetime_replaces_nothing() {
    let desk = Desk::of_service();
    let unknown = desk.file("unknown");
    fs::create_dir(&unknown).unwrap();
    let places = SafePlaces::within(desk.folder.path());
    let places = places.that_answer(|folder| match folder.ends_with("unknown") {
        true => Lifetime::Unknown,
        false => Lifetime::Lasting,
    });
    desk.home.keep_copies_in(places);
    desk.mark(1.0);
    let marks = desk.markers();
    let copy = desk.copy_is_due().unwrap();
    desk.act(SAVE_AS, json!({ "path": unknown.join("film.fcreator") }))
        .unwrap();
    assert_eq!(markers_in(&copy), marks);
    desk.mark(2.0);
    let silent = SafePlaces::within(&unknown).that_answer(|_| Lifetime::Unknown);
    desk.home.keep_copies_in(silent);
    let kept = desk.copy_is_due();
    let is_honest = matches!(kept, Err(NotSafe::UntilRestart { .. }));
    assert!(is_honest, "{kept:?}");
    assert!(copy.exists());
}

/// Новая копия легла, но один из ответов человека не читается: вдруг об этой работе он уже ответил, и новую ему не предложат. Прежнюю до тех пор не убирают.
#[cfg(unix)]
#[test]
fn a_copy_that_may_not_be_offered_replaces_nothing() {
    use std::os::unix::fs::PermissionsExt as _;
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    desk.mark(1.0);
    let first = desk.copy_is_due().unwrap();
    let answer = first.with_file_name(".1-1-1.answer");
    fs::write(&answer, "{}").unwrap();
    let allow = |mode| fs::set_permissions(&answer, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o000);
    desk.mark(2.0);
    let second = desk.copy_is_due().unwrap();
    assert!(first.exists() && second.exists());
    fs::remove_file(&answer).unwrap();
    desk.mark(3.0);
    let third = desk.copy_is_due().unwrap();
    assert!(!first.exists() && !second.exists() && third.exists());
}

/// Что положить на место копии, когда о файле спросят в который раз.
static REPLACES: Mutex<Option<(usize, PathBuf, Vec<u8>)>> = Mutex::new(None);

fn lasts_and_replaces(_: &Path) -> Lifetime {
    let mut plan = REPLACES.lock().unwrap();
    if let Some((left, copy, project)) = plan.as_mut() {
        *left -= 1;
        if *left == 0 {
            fs::write(copy, project).unwrap();
            *plan = None;
        }
    }
    Lifetime::Lasting
}

/// Копия лишняя: вся работа в файле. Пока под замком ждали ответа об этом файле, на место копии положили настоящий проект, мимо всяких замков.
#[test]
fn a_project_put_over_a_copy_at_the_last_moment_stays() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    desk.mark(1.0);
    let copy = desk.copy_is_due().unwrap();
    let survivor = Survivor::of(&copy);
    desk.act(SAVE, Value::Null).unwrap();
    survivor.is_still_there();
    desk.home.let_go();
    let project = encode(&Project::new(Default::default())).unwrap();
    // Сперва спрашивают издали, потом ещё раз, уже держа копию.
    *REPLACES.lock().unwrap() = Some((2, copy.clone(), project.clone()));
    let places = desk.home.safe_places().that_answer(lasts_and_replaces);
    places.untold_now(&[film]);
    assert!(REPLACES.lock().unwrap().is_none(), "второй раз не спросили");
    assert!(copy.exists(), "проект убрали как копию");
    assert_eq!(fs::read(&copy).unwrap(), project);
}

/// Копия легла с опозданием, и новее неё была запись в файле. Но файл за это время подменили: опоздавшая — последнее, что есть, и её не забирают.
#[test]
fn a_late_copy_stays_when_the_newer_work_is_gone() {
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    desk.mark(1.0);
    let marks = desk.markers();
    let film = desk.file("film.fcreator");
    let (tell_written, written) = std::sync::mpsc::channel();
    let (go_on, may_go_on) = std::sync::mpsc::channel::<()>();
    let may_go_on = Mutex::new(may_go_on);
    let late = Work::of(&desk.host, &desk.home).pausing_when_written(move || {
        tell_written.send(()).unwrap();
        may_go_on.lock().unwrap().recv().unwrap();
    });
    let kept = std::thread::scope(|scope| {
        let places = desk.home.safe_places();
        let keeping = scope.spawn(move || places.keep_calmly(late));
        written.recv().expect("копию не записали");
        desk.mark(2.0);
        desk.act(SAVE_AS, json!({ "path": film })).unwrap();
        fs::write(&film, THEIRS).unwrap();
        go_on.send(()).unwrap();
        keeping.join().unwrap()
    });
    let copy = kept.expect("последнюю копию забрали");
    assert_eq!(markers_in(copy.path()), marks);
    let places = desk.home.safe_places();
    assert!(
        places.untold_now(&[]).is_empty(),
        "с этой работой ещё сидят"
    );
}

/// То же, когда опоздавшую ещё и не начинали писать: «новее уже лежит» говорили о файле, которого больше нет.
#[test]
fn a_late_copy_is_made_when_the_newer_work_is_gone() {
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    desk.mark(1.0);
    let marks = desk.markers();
    let late = Work::of(&desk.host, &desk.home);
    desk.mark(2.0);
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    fs::write(&film, THEIRS).unwrap();
    let copy = desk.home.safe_places().keep_calmly(late).unwrap();
    assert_eq!(markers_in(copy.path()), marks);
}

/// То же, когда новее была другая копия, а её успели стереть.
#[test]
fn a_late_copy_stays_when_the_newer_copy_is_gone() {
    let desk = Desk::of_service();
    let [own, shared] = ["own", "shared"].map(|name| {
        let folder = desk.file(name);
        fs::create_dir(&folder).unwrap();
        folder
    });
    let places = SafePlaces::of(Some(own.clone()), [shared]).that_live(Lifetime::Lasting);
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let marks = desk.markers();
    let (open, gate) = std::sync::mpsc::channel::<()>();
    let (gate, came) = (Mutex::new(Some(gate)), AtomicBool::new(false));
    let work = Work::of(&desk.host, &desk.home).pausing_when_written(move || {
        // Ждёт только первый.
        if !came.swap(true, Ordering::AcqRel) {
            let gate = gate.lock().unwrap().take().unwrap();
            gate.recv().unwrap();
        }
    });
    let aside = desk.home.put_aside(work).unwrap();
    fs::remove_file(aside.copy().path()).unwrap();
    open.send(()).unwrap();
    places.wait_for_late_copies();
    desk.home.let_go();
    let left = own.join("Unsaved projects").join("Untitled.fcreator");
    assert!(left.exists(), "последнюю копию забрали");
    assert_eq!(markers_in(&left), marks);
}
