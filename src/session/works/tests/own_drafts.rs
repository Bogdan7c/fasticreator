//! Черновик и готовое своё, только пока это тот самый файл: чужое под тем же именем не берут и не убирают.
use super::{
    draft_book::Disk,
    drafts::{self, FileSeen},
    drafts_kept::{by_content, crash, marks, note, placed, tidied},
    endings::Place,
    replacing::{AWAITED, told},
    *,
};
use std::path::Path;

/// На этом имени теперь другой файл: его положил человек или другая программа.
fn put_other(path: &Path) {
    let other = path.with_extension("other");
    std::fs::write(&other, "mine").unwrap();
    std::fs::rename(other, path).unwrap();
}

fn content(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Черновик дописали, а по его имени положили другой файл. На место тот не встаёт, и с диска его не убирают: он не наш. Свой же черновик исчезает, хотя бы в него всё
/// ещё писали.
#[test]
fn a_file_put_in_the_place_of_a_draft_stays() {
    type Goal =
        fn(&DraftBook, &Place) -> (std::path::PathBuf, Box<dyn FnOnce() -> Option<Refusal>>);
    let exactly: Goal = |book, place| {
        let draft = book.draft(drafts::Place::Exactly(place.piece(1)), "own", None);
        let draft = draft.unwrap();
        let path = draft.path().to_owned();
        let ready = draft.seal().unwrap();
        (path, Box::new(move || told(ready.publish(AWAITED)).err()))
    };
    let named: Goal = |book, place| {
        let draft = book.draft(by_content(place), "own", None).unwrap();
        let path = draft.path().to_owned();
        let ready = draft.seal().unwrap();
        (path, Box::new(move || told(ready.publish(AWAITED)).err()))
    };
    let over: Goal = |book, place| {
        std::fs::write(place.piece(1), "former").unwrap();
        let agreed = FileSeen::at(&place.piece(1)).unwrap();
        let draft = book.draft_over(place.piece(1), agreed, None).unwrap();
        let path = draft.path().to_owned();
        let ready = draft.seal().unwrap();
        (
            path,
            Box::new(move || told(drafts::publish_over(ready, || Ok(()), AWAITED)).err()),
        )
    };
    for (case, goal) in [exactly, named, over].into_iter().enumerate() {
        let place = Place::new(&format!("put-in-place-{case}"));
        let book = place.book();
        let (path, publish) = goal(&book, &place);
        put_other(&path);
        let refusal = publish().expect("чужое встало на место");
        assert_eq!(reason(&refusal), reasons::RESULT_NOT_STORED);
        assert_eq!(content(&path).as_deref(), Some("mine"), "случай {case}");

        // Свой, в который пишут и после, убирают.
        let (path, publish) = goal(&book, &place);
        std::fs::write(&path, "more").unwrap();
        assert!(publish().is_some());
        assert_eq!(content(&path), None, "случай {case}: свой остался");
    }
    // И тот, который бросили недописанным.
    let place = Place::new("put-in-place-early");
    let book = place.book();
    let begin = || {
        let draft = book.draft(drafts::Place::Exactly(place.piece(1)), "own", None);
        draft.unwrap()
    };
    let draft = begin();
    let path = draft.path().to_owned();
    std::fs::write(&path, "half").unwrap();
    drop(draft);
    assert_eq!(content(&path), None);
    let draft = begin();
    let path = draft.path().to_owned();
    put_other(&path);
    assert!(draft.seal().is_err(), "чужое запечатали как своё");
    assert_eq!(content(&path).as_deref(), Some("mine"));
}

/// Программа упала, а по имени её черновика теперь лежит чужой файл или ссылка. Уборка следующего запуска его не трогает, как и тот, о котором не сказано, каким он заведён.
#[test]
fn a_sweep_removes_only_the_very_draft() {
    let place = Place::new("swept-own");
    std::fs::create_dir_all(place.folder()).unwrap();
    let page = place.book_folder().join("1-1-0");
    std::fs::create_dir_all(&page).unwrap();
    std::fs::write(page.join("lock"), b"").unwrap();
    let draft = |number: u32| {
        let draft = place
            .folder()
            .join(format!(".fasticreator-draft-1-1-0-{number}.dat"));
        std::fs::write(&draft, "half").unwrap();
        note(&page.join(number.to_string()), &draft);
        draft
    };
    let (own, replaced, nameless) = (draft(0), draft(1), draft(2));
    put_other(&replaced);
    let nothing = json!({ "draft": nameless, "created": null });
    std::fs::write(page.join("2"), nothing.to_string()).unwrap();
    #[cfg(unix)]
    let link = {
        let (link, film) = (draft(3), place.piece(1));
        std::fs::rename(&link, &film).unwrap();
        std::os::unix::fs::symlink(&film, &link).unwrap();
        link
    };
    place.book().sweep();
    assert!(!page.exists(), "страница упавшего запуска осталась");
    assert_eq!(content(&own), None);
    assert_eq!(content(&replaced).as_deref(), Some("mine"));
    assert_eq!(content(&nameless).as_deref(), Some("half"));
    #[cfg(unix)]
    assert_eq!(content(&link).as_deref(), Some("half"));
}

/// Пометку о готовом пишут на диск самой книги, а он задумался. Кодер тем временем дописал черновик, или его подменили. Сверка была раньше, но на место он не встаёт.
#[test]
fn a_draft_is_checked_again_once_it_is_marked() {
    type Meanwhile = fn(&Path);
    let writes: Meanwhile = |path| std::fs::write(path, "half and the rest").unwrap();
    for (case, meanwhile) in [writes, put_other].into_iter().enumerate() {
        for goal in [
            |place: &Place| drafts::Place::Exactly(place.piece(1)),
            by_content,
        ] {
            let place = Place::new(&format!("marked-slowly-{case}"));
            let book = place.book();
            let draft = book.draft(goal(&place), "own", None).unwrap();
            let path = draft.path().to_owned();
            std::fs::write(&path, "half").unwrap();
            let ready = draft.seal().unwrap();
            book.once_marked(move || meanwhile(&path));
            let refusal = told(ready.publish(AWAITED))
                .err()
                .expect("недописанное встало на место");
            assert_eq!(reason(&refusal), reasons::RESULT_NOT_STORED);
            assert_eq!(marks(&place), 0, "помнят о том, чего нет");
            assert!(!place.piece(1).exists());
        }
    }
}

/// Под именем по содержимому лежит ссылка на файл соседней работы, которого ещё не приняли. Своим его не считают: ту работу отвергли бы, файл убрали, и принятая правка
/// вела бы в пустоту. Ссылка, вставшая вместо уже поставленного, — тоже не он.
#[cfg(unix)]
#[test]
fn a_link_is_not_a_file_named_by_its_content() {
    let place = Place::new("linked");
    let book = place.book();
    let first = placed(&book, by_content(&place), "same").unwrap();
    drafts::Placed::keep_all(vec![first]);
    tidied(&book);
    let named = place.folder().join(&place.files()[0]);
    let awaited = placed(&book, drafts::Place::Exactly(place.piece(1)), "same").unwrap();
    std::fs::remove_file(&named).unwrap();
    std::os::unix::fs::symlink(place.piece(1), &named).unwrap();
    for own in [&book, &place.book()] {
        let refusal = placed(own, by_content(&place), "same").err();
        let refusal = refusal.expect("ссылку приняли за свой файл");
        assert_eq!(reason(&refusal), reasons::PLACE_TAKEN);
    }
    drop(awaited);
    tidied(&book);
    // Файл, который книга запомнила, переехал, а на его имени ссылка на него же.
    std::fs::remove_file(&named).unwrap();
    let second = placed(&book, by_content(&place), "same").unwrap();
    std::mem::forget(second);
    let elsewhere = place.piece(7);
    std::fs::rename(&named, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &named).unwrap();
    assert!(placed(&book, by_content(&place), "same").is_err());
}

/// Файл упавшего запуска переложили, а на его месте оставили ссылку на него же. Готовым её не берут: за ней уже не своё место.
#[cfg(unix)]
#[test]
fn a_link_is_not_a_file_of_a_crashed_run() {
    let place = Place::new("crashed-link");
    let made_for = crash(&place);
    std::fs::rename(place.piece(1), place.piece(2)).unwrap();
    std::os::unix::fs::symlink(place.piece(2), place.piece(1)).unwrap();
    assert!(place.book().made_before(&made_for, None).is_none());
    assert_eq!(place.files(), ["film.1.dat", "film.2.dat"]);
}

/// Диск самой книги завис, а файлы лежат на другом. Отвергнутое с живого диска исчезает одно за другим, и ждут зависшего только пометки.
#[test]
fn a_dead_disk_of_the_book_holds_only_the_marks() {
    let place = Place::new("dead-book");
    let book = place.book();
    let dead = Gate::default();
    let gate = dead.clone();
    book.before_chores(move |disk| {
        if *disk == Disk::OfTheBook {
            gate.pass();
        }
    });
    for number in 1..=3 {
        let file = placed(&book, drafts::Place::Exactly(place.piece(number)), "same");
        drop(file.unwrap());
        let deadline = Instant::now() + PATIENCE;
        while place.piece(number).exists() {
            assert!(Instant::now() < deadline, "файл {number} ждёт чужого диска");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert_eq!(marks(&place), 3);
    dead.open();
    tidied(&book);
    assert_eq!(marks(&place), 0);
}
