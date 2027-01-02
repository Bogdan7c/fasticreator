//! Сберечь мало: следующий запуск обязан копию найти, а спрашивая о ней — сказать, чего не узнал. Негде запомнить место, не прочёлся ответ, молчит файл — каждому своё имя.
use super::{offered::Survivor, proven::spoil_the_first_mark, *};
use crate::session::project::{
    Doubt, Step,
    slow_file::SlowFile,
    trial::{self, Fault, Plan, Trial},
};
use document::{atomic_file::faults::folder_fails, disk::Op};
use std::{fs, io::ErrorKind, os::unix::fs::PermissionsExt as _};

const COPIES: &str = "Unsaved projects";

fn allow(folder: &Path, mode: u32) {
    fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
}

fn folders<const COUNT: usize>(desk: &Desk, names: [&str; COUNT]) -> [PathBuf; COUNT] {
    names.map(|name| {
        let folder = desk.file(name);
        fs::create_dir(&folder).unwrap();
        folder
    })
}

/// Личная папка закрыта, и копия легла рядом с проектом. Запомнить это негде вовсе или только до перезагрузки: говорят об этом сразу, а прежнюю копию, которую найти можно, такой не заменяют.
#[test]
fn a_copy_nobody_will_find_is_told_about_at_once() {
    let in_memory = |folder: &Path| match folder.iter().any(|part| part == "shared") {
        true => Lifetime::UntilRestart,
        false => Lifetime::Lasting,
    };
    for has_shared in [false, true] {
        let desk = Desk::of_service();
        let [own, shared, films] = folders(&desk, ["own", "shared", "films"]);
        let film = films.join("film.fcreator");
        desk.act(SAVE_AS, json!({ "path": film })).unwrap();
        let places = SafePlaces::of(Some(own.clone()), has_shared.then_some(shared));
        let places = places.that_answer(in_memory);
        desk.home.keep_copies_in(places.clone());
        desk.mark(1.0);
        let first = desk.copy_is_due().unwrap();
        let personal = own.join(COPIES);
        allow(&personal, 0o500);
        desk.mark(2.0);
        let marks = desk.markers();
        let kept = desk.copy_is_due();
        let Err(NotSafe::OnlyByHand { copy }) = kept else {
            panic!("{has_shared}: {kept:?}");
        };
        assert_eq!(copy.parent(), Some(&*films));
        assert_eq!(markers_in(&copy), marks);
        allow(&personal, 0o700);
        assert!(first.exists(), "прежнюю нашли бы, а её убрали");
        // Папка снова открыта — и работа снова в безопасности, а лишнее уходит.
        desk.mark(3.0);
        let found = desk.copy_is_due().unwrap();
        assert_eq!(found.parent(), Some(&*personal));
        assert!(!first.exists() && !copy.exists());
    }
}

/// Имя проекта начинается с точки. Копию рядом с ним видно в папке, и находят её как любую другую.
#[test]
fn a_copy_of_a_hidden_project_is_found() {
    let desk = Desk::of_service();
    let [own, shared, films] = folders(&desk, ["own", "shared", "films"]);
    desk.act(SAVE_AS, json!({ "path": films.join(".film.fcreator") }))
        .unwrap();
    allow(&own, 0o500);
    let places = SafePlaces::of(Some(own.clone()), [shared]).that_live(Lifetime::Lasting);
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let copy = desk.copy_is_due().unwrap();
    allow(&own, 0o700);
    assert_eq!(copy.file_name().unwrap(), "film (unsaved copy).fcreator");
    desk.home.let_go();
    assert_eq!(places.untold(&[]), std::slice::from_ref(&copy));
    // Такие копии оставляли и прежние сборки, только с точкой.
    let hidden = copy.with_file_name(".film (unsaved copy).fcreator");
    let text = fs::read_to_string(&copy).unwrap();
    let print = |path: &Path| FilePrint::of(path.as_os_str().as_encoded_bytes()).to_string();
    let real = copy.canonicalize().unwrap();
    let there = real.with_file_name(".film (unsaved copy).fcreator");
    fs::write(&hidden, text.replace(&print(&real), &print(&there))).unwrap();
    fs::remove_file(&copy).unwrap();
    assert_eq!(places.untold(&[]), [hidden]);
}

/// Личную папку перенесли вместе с копиями: её переименовали, или дом человека теперь зовётся иначе. В копиях сказано прежнее место, но это всё та же несохранённая работа: её предлагают,
/// открывают спасённой, а убирать за человеком не берутся.
#[test]
fn copies_that_moved_with_their_folder_are_offered() {
    let desk = Desk::of_service();
    let [own] = folders(&desk, ["own"]);
    desk.home.keep_copies_in(SafePlaces::within(&own));
    desk.mark(1.0);
    let marks = desk.markers();
    let copy = desk.copy_is_due().unwrap();
    desk.home.let_go();
    let moved = desk.file("moved");
    fs::rename(&own, &moved).unwrap();
    let places = SafePlaces::within(&moved);
    let there = moved.join(copy.strip_prefix(&own).unwrap());
    for launch in 1..=2 {
        let offered = places.untold(&[]);
        assert_eq!(offered, std::slice::from_ref(&there), "запуск {launch}");
    }
    let next = Desk::of_service();
    next.home.keep_copies_in(places.clone());
    let newest = json!({ "copy": "newest" });
    next.act_as(next.owner, OPEN, newest).unwrap();
    assert_eq!(next.markers(), marks);
    assert_eq!(next.host.file_state(), FileState::Unsaved);
    assert!(next.home.path().is_none(), "это копия, а не дом проекта");
    let film = next.file("film.fcreator");
    next.act(SAVE_AS, json!({ "path": film })).unwrap();
    next.home.let_go();
    assert!(places.untold(&[film]).is_empty(), "работа уже в файле");
}

fn offered(desk: &Desk) -> (Vec<(PathBuf, Doubt)>, usize) {
    let (found, unknown) = desk.home.left_over();
    let copies = found.copies.into_iter();
    (
        copies.map(|found| (found.copy.path, found.doubt)).collect(),
        unknown,
    )
}

/// От работы отказались, а ответ не читается. Прятать её нельзя, но и молчать о том, что ответ был, тоже.
#[test]
fn an_answer_that_cannot_be_read_is_named() {
    let desk = Desk::of_service();
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places);
    desk.mark(1.0);
    let copy = desk.copy_is_due().unwrap();
    desk.act(NEW, json!({ "unsaved": "discard", "work": desk.work() }))
        .unwrap();
    assert_eq!(offered(&desk), (Vec::new(), 0));
    let notes = fs::read_dir(copy.parent().unwrap()).unwrap();
    let mut notes = notes.map(|entry| entry.unwrap().path());
    let answer = notes
        .find(|path| path.to_str().unwrap().ends_with(".answer"))
        .expect("ответа нет");
    allow(&answer, 0o000);
    let (copies, unknown) = offered(&desk);
    let doubt = Doubt {
        has_unread_note: true,
        ..Doubt::default()
    };
    assert_eq!(copies, [(copy, doubt)]);
    assert_eq!(unknown, 1);
    allow(&answer, 0o600);
    assert_eq!(offered(&desk), (Vec::new(), 0));
}

/// Испортился один знак: в ответе — и он не касается уже никого, в самой копии — и узнать, о ней ли ответ, нельзя. Предлагают, но не молча.
#[test]
fn one_damaged_sign_in_an_answer_or_a_copy_is_a_doubt() {
    for ending in [".answer", ".fcreator"] {
        let desk = Desk::of_service();
        let places = SafePlaces::within(desk.folder.path());
        desk.home.keep_copies_in(places.clone());
        desk.mark(1.0);
        let copy = desk.copy_is_due().unwrap();
        desk.act(NEW, json!({ "unsaved": "discard", "work": desk.work() }))
            .unwrap();
        assert_eq!(offered(&desk), (Vec::new(), 0));
        // Прибирает поиск уже после ответа, и испорченное забыл бы раньше, чем о нём спросят.
        places.wait_until_tidied();
        let inside = fs::read_dir(copy.parent().unwrap()).unwrap();
        let mut inside = inside.map(|entry| entry.unwrap().path());
        let spoilt = inside.find(|path| path.to_str().unwrap().ends_with(ending));
        spoil_the_first_mark(&spoilt.unwrap());
        let (copies, _) = offered(&desk);
        let doubt = Doubt {
            has_unread_note: true,
            ..Doubt::default()
        };
        assert_eq!(copies, [(copy, doubt)], "{ending}");
    }
}

/// Копию стёр уборщик диска, а окно, которое её открыло, сидит с ней по-прежнему и имя её держит. Соседнее окно завело такой же проект без имени: его копия ложится под следующим именем, а
/// не пропадает из-за занятого.
#[test]
fn a_name_held_by_another_window_does_not_cost_the_copy() {
    let (first, second) = (Desk::of_service(), Desk::of_service());
    let places = SafePlaces::within(first.folder.path());
    for desk in [&first, &second] {
        desk.home.keep_copies_in(places.clone());
        desk.mark(1.0);
    }
    let erased = first.copy_is_due().unwrap();
    fs::remove_file(&erased).unwrap();
    let copy = second.copy_is_due().expect("копия не легла");
    assert_ne!(copy, erased);
    assert_eq!(markers_in(&copy), second.markers());
    assert!(!erased.exists(), "на занятом имени остался пустой файл");
}

/// Последняя копия испорчена посередине: начало цело, и по нему она новее прежней. Прежнюю она не прячет: открыть можно как раз её, а о последней говорят, что она не прочлась.
#[test]
fn a_damaged_copy_does_not_hide_the_former_one() {
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    desk.mark(1.0);
    let marks = desk.markers();
    let former = Survivor::of(&desk.copy_is_due().unwrap());
    desk.mark(2.0);
    let last = desk.copy_is_due().unwrap();
    former.is_still_there();
    desk.home.let_go();
    let (copies, unknown) = offered(&desk);
    assert_eq!((copies.len(), unknown), (1, 0));
    assert_eq!(copies[0].0, last, "обе целы, и нужна одна последняя");
    let whole = fs::read(&last).unwrap();
    fs::write(&last, &whole[..whole.len() - 20]).unwrap();
    let (copies, unknown) = offered(&desk);
    assert_eq!(copies, [(former.path().to_owned(), Doubt::default())]);
    assert_eq!(unknown, 1, "о последней промолчали");
    let newest = json!({ "copy": "newest", "unsaved": "discard", "work": desk.work() });
    desk.act_as(desk.owner, OPEN, newest).unwrap();
    assert_eq!(desk.markers(), marks);
    assert!(last.exists(), "испорченную копию убрали сами");
}

/// Работу записали в файл, а копию убрать не успели. Файл на медленном диске: пока он молчит, копию предлагают с оговоркой, а ответил — и предлагать нечего.
#[test]
fn a_silent_file_is_an_answer_of_its_own() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    let places = SafePlaces::within(desk.folder.path());
    let places = places.near(std::slice::from_ref(&film));
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let survivor = Survivor::of(&desk.copy_is_due().unwrap());
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    survivor.is_still_there();
    desk.home.let_go();
    let inside = fs::read(&film).unwrap();
    fs::remove_file(&film).unwrap();
    let slow = SlowFile::at(film.clone(), inside);
    // Прибирают за прошлыми запусками потом: вдвоём из медленного файла не читают.
    let (answered, may_tidy) = std::sync::mpsc::channel::<()>();
    let may_tidy = Mutex::new(may_tidy);
    let hurried = places.clone().on_disk(
        || PATIENCE,
        move |step, _| {
            if step == Step::TidyUp {
                let _ = may_tidy.lock().unwrap().recv_timeout(PATIENCE);
            }
            Ok(())
        },
    );
    let hurried = hurried.waits_for_places(Duration::from_millis(200));
    let mut search = Search::begin(&hurried, &[], || ());
    let found = search.in_time();
    assert_eq!(found.copies.len(), 1, "пока файл молчит, работу не прячут");
    assert_eq!(found.copies[0].doubt.files, std::slice::from_ref(&film));
    assert!(!search.is_over() && search.unknown() == 1);
    slow.while_it_is_read(|| ());
    let after = search.waits(PATIENCE);
    assert!(after.is_empty(), "работа в файле: {after:?}");
    assert!(search.is_over() && search.unknown() == 0);
    drop(answered);
    places.wait_until_tidied();
}

/// Файла, в котором работа, возможно, лежит, нам не дают прочесть. Это не «её там нет».
#[test]
fn a_file_that_is_closed_to_us_leaves_a_doubt() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    desk.mark(1.0);
    let copy = desk.copy_is_due().unwrap();
    desk.home.let_go();
    allow(&film, 0o000);
    let (copies, unknown) = offered(&desk);
    allow(&film, 0o600);
    let doubt = Doubt {
        files: vec![film.canonicalize().unwrap()],
        ..Doubt::default()
    };
    assert_eq!((copies, unknown), (vec![(copy, doubt)], 1));
}

/// Безымянный проект сохранили впервые, и программу убили в тот же миг, как файл встал на место: ни прибрать, ни запомнить она ничего не успела. Недавние проекты человек помнить запретил. Старого
/// поверх сохранённого всё равно не предлагают: куда работу записывали, известно заранее.
#[test]
fn a_new_place_is_known_before_anything_is_written_there() {
    let desk = Desk::of_service();
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let copy = desk.copy_is_due().unwrap();
    desk.mark(2.0);
    let marks = desk.markers();
    let film = desk.file("film.fcreator");
    let killed = Plan {
        at: trial::Place::first(Op::Rename, "allowed/film.fcreator"),
        fault: Fault::KilledAfter,
    };
    let (trial, guard) = Trial::over(desk.folder.path(), (film.clone(), Vec::new()), Some(killed));
    // Что программе ответили, слышать уже некому.
    let _ = desk.act(SAVE_AS, json!({ "path": film }));
    assert!(trial.is_over(), "{trial:#?}");
    drop(guard);
    desk.home.let_go();
    assert!(film.exists() && copy.exists(), "убили не в тот миг");
    assert_eq!(markers_in(&film), marks);
    let notes = || {
        let all = fs::read_dir(desk.folder.path().join(COPIES)).unwrap();
        let names = all.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        names.filter(|name| name.ends_with(".saved-to")).count()
    };
    assert_eq!(notes(), 1);
    let survivor = Survivor::of(&copy);
    assert!(places.untold(&[]).is_empty(), "предложили старое");
    assert!(!copy.exists(), "и прибрали лишнее");
    assert_eq!(notes(), 0, "записка своё отслужила");
    // А пропади сам файл — записка ничего не прячет.
    survivor.is_still_there();
    fs::remove_file(film).unwrap();
    assert_eq!(places.untold(&[]), [copy]);
}

/// Прежнюю копию убрать не дали: её папку закрыли. Ни прежней, ни новой это не касается: о последней работе спросят.
#[test]
fn a_copy_that_cannot_be_removed_hides_nothing() {
    let desk = Desk::of_service();
    let [own, shared] = folders(&desk, ["own", "shared"]);
    let places = SafePlaces::of(Some(own.clone()), [shared]).that_live(Lifetime::Lasting);
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let first = desk.copy_is_due().unwrap();
    allow(&own.join(COPIES), 0o500);
    desk.mark(2.0);
    let marks = desk.markers();
    let second = desk.copy_is_due().unwrap();
    assert!(first.exists() && !second.starts_with(&own));
    desk.act(NEW, json!({ "unsaved": "keep_copy" })).unwrap();
    desk.home.let_go();
    allow(&own.join(COPIES), 0o700);
    assert_eq!(places.untold(&[]), std::slice::from_ref(&second));
    assert_eq!(markers_in(&second), marks);
}

/// Записка о новом месте ложится раньше файла: сорвалась запись или нет, на работу она не влияет.
#[test]
fn a_place_that_took_nothing_hides_nothing() {
    let desk = Desk::of_service();
    let [closed] = folders(&desk, ["closed"]);
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let copy = desk.copy_is_due().unwrap();
    allow(&closed, 0o500);
    desk.act(SAVE_AS, json!({ "path": closed.join("film.fcreator") }))
        .unwrap_err();
    allow(&closed, 0o700);
    desk.home.let_go();
    assert_eq!(places.untold(&[]), [copy]);
}

/// Файл лёг на место, а папка ответила ошибкой диска. Сохранённым проект не называют, копию не трогают ни сейчас, ни при следующем запуске, и следующая попытка сохраняет по-настоящему.
#[test]
fn a_save_the_disk_did_not_confirm_keeps_the_copy() {
    let desk = Desk::of_service();
    let [films] = folders(&desk, ["films"]);
    let film = films.join("film.fcreator");
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let copy = desk.copy_is_due().unwrap();
    let real = films.canonicalize().unwrap();
    let fault = folder_fails(&real, ErrorKind::StorageFull);
    let refusal = desk.act(SAVE_AS, json!({ "path": film })).unwrap_err();
    let why = refusal.details["why"].to_string();
    assert!(why.contains("did not confirm"), "{why}");
    assert_ne!(desk.host.file_state(), FileState::Saved);
    assert!(film.exists() && copy.exists());
    // Тот же файл увидел бы и следующий запуск: работа в нём есть, а переживёт ли он обрыв питания, диск не обещал.
    places.untold(std::slice::from_ref(&film));
    assert!(copy.exists(), "поверили файлу, за который диск не ручается");
    drop(fault);
    desk.act(SAVE_AS, json!({ "path": film, "if_exists": "replace" }))
        .unwrap();
    assert!(!copy.exists());
}

/// Сетевые и съёмные диски папок не сбрасывают вовсе. Это не ошибка: проект сохранён, и лишняя копия уходит. Иначе там они копились бы вечно.
#[test]
fn a_disk_that_cannot_sync_folders_does_not_collect_copies() {
    for kind in [ErrorKind::Unsupported, ErrorKind::InvalidInput] {
        let desk = Desk::of_service();
        let [films] = folders(&desk, ["films"]);
        let film = films.join("film.fcreator");
        let places = SafePlaces::within(desk.folder.path());
        desk.home.keep_copies_in(places.clone());
        let _fault = folder_fails(&films.canonicalize().unwrap(), kind);
        desk.mark(1.0);
        let copy = desk.copy_is_due().unwrap();
        let survivor = Survivor::of(&copy);
        desk.act(SAVE_AS, json!({ "path": film })).unwrap();
        assert!(!copy.exists(), "{kind:?}: копия осталась после записи");
        survivor.is_still_there();
        desk.home.let_go();
        places.untold_now(&[film]);
        assert!(!copy.exists(), "{kind:?}: и при следующем запуске");
    }
}

/// Место под копию ответило, что файл до диска не дошёл. Сбережённой такую работу не считают, кладут её в следующее место, а недоделанных копий не копят.
#[test]
fn a_copy_the_disk_did_not_confirm_is_laid_elsewhere() {
    let desk = Desk::of_service();
    let [own, shared] = folders(&desk, ["own", "shared"]);
    let places = SafePlaces::of(Some(own.clone()), [shared]).that_live(Lifetime::Lasting);
    desk.home.keep_copies_in(places);
    fs::create_dir(own.join(COPIES)).unwrap();
    let broken = own.join(COPIES).canonicalize().unwrap();
    let _fault = folder_fails(&broken, ErrorKind::StorageFull);
    for second in 1..=3 {
        desk.mark(f64::from(second));
        let copy = desk.copy_is_due().unwrap();
        assert!(!copy.starts_with(&broken), "{}", copy.display());
        assert_eq!(markers_in(&copy), desk.markers());
        let left = fs::read_dir(&broken).unwrap();
        let names = left.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let copies = names.filter(|name| name.ends_with(".fcreator"));
        assert_eq!(copies.count(), 0);
    }
}
