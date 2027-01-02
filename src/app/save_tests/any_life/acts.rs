//! Что в жизни файла проекта бывает. Каждое действие само говорит модели, на что этим согласились.
use super::*;
use crate::{
    model::settings::{FrameSize, SettingsEdit},
    project_file::{Locks, encode},
    session::project::Step,
    ui::confirm::HomelessAnswer,
};

pub(super) type Act = (&'static str, fn(&mut Life));

/// Что бывает. Повторённое бывает чаще.
pub(super) const ACTS: [Act; 65] = [
    ("правит человек", person_edits),
    ("правит человек", person_edits),
    ("правит человек", person_edits),
    ("правит программа", program_edits),
    ("меняет размер кадра", person_resizes),
    ("отменяет", person_undoes),
    ("отменяет", person_undoes),
    ("правит и отменяет", person_edits_in_vain),
    ("правит и отменяет", person_edits_in_vain),
    ("Ctrl+S", person_saves),
    ("Ctrl+S", person_saves),
    ("Save As", person_saves_as),
    ("открывает файл", person_opens),
    ("открывает файл и передумывает", person_changes_their_mind),
    ("открывает файл, а потом другой", person_asks_twice),
    ("новый проект", person_starts_anew),
    ("закрывает окно", person_closes),
    ("закрывает окно", person_closes),
    ("отвечает о правках", person_answers),
    ("отвечает о правках", person_answers),
    ("отвечает о правках", person_answers),
    ("отвечает о файле", person_answers_about_file),
    ("отвечает о файле", person_answers_about_file),
    ("вышел срок автосохранения", time_comes),
    ("вышел срок копии", copy_comes_due),
    ("вышел срок копии", copy_comes_due),
    ("вышел срок копии", copy_comes_due),
    ("вышел срок копии", copy_comes_due),
    ("убили посреди копии", killed_while_copying),
    ("убили посреди копии", killed_while_copying),
    ("убили сразу после записи", killed_after_saving),
    ("правит, пока файл пишут", slow::edits_while_saving),
    ("правит, пока файл пишут", slow::edits_while_saving),
    ("часы перевели", days::clock_is_changed),
    ("прошли месяцы", days::days_pass),
    (
        "сохраняет поверх устаревшей копии",
        days::saves_over_an_expired_copy,
    ),
    (
        "сохраняет поверх устаревшей копии",
        days::saves_over_an_expired_copy,
    ),
    ("диск под копиями зависает или отвечает", copies_hang),
    ("диск под копиями зависает или отвечает", copies_hang),
    ("пересаживается за другое окно", seats::changes_the_window),
    ("пересаживается за другое окно", seats::changes_the_window),
    ("сеанс кончается", system_ends),
    ("сеанс кончается", system_ends),
    ("редактор убили", crash),
    ("чужая запись", someone_writes),
    ("файл удалили", someone_deletes),
    (
        "файл открыли или закрыли в другом редакторе",
        another_editor,
    ),
    ("чужая запись прежней версии", someone_writes_as_before),
    ("переключает автосохранение", person_toggles_autosave),
    ("диск ломается или чинится", disk_breaks),
    ("диск зависает или отвечает", disk_hangs),
    ("диск зависает или отвечает", disk_hangs),
    ("личную папку закрыли или открыли", own_folder_closes),
    ("папку проекта закрыли или открыли", film_folder_closes),
    ("программа сохраняет", program_saves),
    ("программа открывает", program_opens),
    ("программа начинает новый", program_starts_anew),
    ("диск замолкает навсегда", silence::disk_goes_silent),
    ("диск замолкает навсегда", silence::disk_goes_silent),
    (
        "файл подменяют, пока о нём спрашивают диск",
        wounds::swapped_while_the_disk_is_asked,
    ),
    (
        "файл подменяют, пока о нём спрашивают диск",
        wounds::swapped_while_the_disk_is_asked,
    ),
    ("в копии портится отметка", wounds::a_mark_is_damaged),
    ("в копии портится отметка", wounds::a_mark_is_damaged),
    ("копию стёрли", wounds::someone_removes_a_copy),
    ("компьютер перезагрузили", wounds::restarts),
];

/// Что бывает, пока человека спрашивают: чаще всего он отвечает, но мир вокруг его не ждёт.
pub(super) const WHILE_ASKED: [Act; 11] = [
    ("отвечает о правках", person_answers),
    ("отвечает о правках", person_answers),
    ("отвечает о файле", person_answers_about_file),
    ("отвечает о файле", person_answers_about_file),
    ("правит человек", person_edits),
    ("программа сохраняет", program_saves),
    (
        "программа сохраняет, а человек уже нажимает",
        answers_come_late,
    ),
    (
        "программа сохраняет, а человек уже нажимает",
        answers_come_late,
    ),
    (
        "программа сохраняет, а человек уже нажимает",
        answers_come_late,
    ),
    ("чужая запись", someone_writes),
    ("диск зависает или отвечает", disk_hangs),
];

/// Человек целится в кнопку вопроса, а программа в этот миг записывает проект, может быть и в другой файл.
fn answers_come_late(life: &mut Life) {
    program_saves(life);
    match life.app.save.stuck() {
        Some(_) => person_answers_about_file(life),
        None => person_answers(life),
    }
}

/// Терять нечего, а номер занят: его ещё допишут в файл.
fn person_edits_in_vain(life: &mut Life) {
    person_edits(life);
    person_undoes(life);
}

pub(super) fn person_edits(life: &mut Life) {
    life.unique += 1;
    edit_document(&mut life.app, f64::from(life.unique));
    life.has_edited();
}

fn program_edits(life: &mut Life) {
    life.unique += 1;
    let at = Time::try_from_secs_f64(f64::from(life.unique)).unwrap();
    let (session, link) = &life.neighbour;
    let marker = EditorCommand::AddMarker { at };
    // Проект сменился, или человек с ним расстаётся: это тоже ответ.
    let done = session.apply(*link, Default::default(), marker);
    life.told.push(format!("  принято: {}", done.is_ok()));
    life.app.controller.look();
    life.has_edited();
}

pub(super) fn person_resizes(life: &mut Life) {
    life.unique += 1;
    let size = FrameSize::new(1000 + life.unique * 2, 500).unwrap();
    let edits = vec![SettingsEdit::FrameSize(size)];
    life.app
        .apply_command(EditorCommand::EditProjectSettings { edits });
    life.has_edited();
}

pub(super) fn person_undoes(life: &mut Life) {
    // Отменять может быть и нечего.
    let _ = life.app.controller.undo();
    life.has_edited();
}

/// Места у проекта ещё нет, и человек называет его тут же. О занятом имени системный диалог спрашивает сам.
fn names_a_place(life: &mut Life) {
    let path = life.file();
    life.gives_up(&path);
    *life.hand.0.lock().unwrap() = Some(path.clone());
    life.aimed = Some(path);
}

/// Человек велел сохранить. Диск занят прежней записью — просьба ждёт и берёт то, что открыто, когда до неё дойдёт очередь.
fn is_asked_to_save(life: &mut Life) {
    life.ledger.is_asked_to_save(&life.open);
    life.is_saving_everything |= life.app.save.is_writing();
}

pub(super) fn person_saves(life: &mut Life) {
    is_asked_to_save(life);
    if life.app.save.location().is_none() {
        names_a_place(life);
    }
    life.app.apply_file_choice(FileMenuChoice::Save);
}

pub(super) fn person_saves_as(life: &mut Life) {
    is_asked_to_save(life);
    names_a_place(life);
    life.app.apply_file_choice(FileMenuChoice::SaveAs);
}

fn person_opens(life: &mut Life) {
    let path = life.file();
    life.told.push(format!("  {}", path.display()));
    life.app.apply_file_choice(FileMenuChoice::OpenRecent(path));
}

/// Пока файл читают, выходит ещё одна правка, и человек остаётся с тем, что было.
fn person_changes_their_mind(life: &mut Life) {
    person_opens(life);
    if life.dice.roll(2) == 0 {
        person_edits(life);
    }
    let app = &mut life.app;
    app.save.stop_opening(&mut app.save_events);
    app.flush_save_events();
}

/// Вторая просьба, пока первую ещё не исполнили.
fn person_asks_twice(life: &mut Life) {
    person_opens(life);
    match life.dice.roll(3) {
        0 => person_starts_anew(life),
        1 => person_closes(life),
        _ => person_opens(life),
    }
}

fn person_starts_anew(life: &mut Life) {
    life.app.apply_file_choice(FileMenuChoice::New);
}

fn person_closes(life: &mut Life) {
    life.app.request_close();
}

fn person_answers(life: &mut Life) {
    if life.app.save.question().is_none() {
        return;
    }
    let answer = life.dice.pick(&[
        UnsavedAnswer::Save,
        UnsavedAnswer::Discard,
        UnsavedAnswer::Cancel,
    ]);
    life.told.push(format!("  {answer:?}"));
    match answer {
        UnsavedAnswer::Save => {
            life.is_saving_everything = true;
            life.ledger.is_asked_to_save(&life.open);
            if life.app.save.location().is_none() {
                names_a_place(life);
            }
        }
        UnsavedAnswer::Discard => {
            life.ledger.is_given_up(&life.open);
            life.refused.insert(life.open.clone());
        }
        UnsavedAnswer::Cancel => {}
    }
    life.app.apply_unsaved_answer(answer);
}

fn person_answers_about_file(life: &mut Life) {
    if life.app.save.stuck().is_none() {
        return;
    }
    let choice = life.dice.pick(&[
        FileChoice::SaveAs,
        FileChoice::Replace,
        FileChoice::OpenTheirs,
        FileChoice::Later,
    ]);
    life.told.push(format!("  {choice:?}"));
    match choice {
        FileChoice::SaveAs => {
            life.ledger.is_asked_to_save(&life.open);
            names_a_place(life);
        }
        FileChoice::Replace => {
            life.ledger.is_asked_to_save(&life.open);
            life.agrees_to_replace();
        }
        FileChoice::OpenTheirs => life.ledger.is_set_aside(&life.open),
        FileChoice::Later => {}
    }
    life.app.answer_file_question(choice);
}

fn time_comes(life: &mut Life) {
    // Пока диск держит прежнюю запись, до срока дело не доходит, а без автосохранения срока и нет.
    if !life.disk.now().is_held && life.app.save.autosave_enabled() {
        life.app.save.time_is_up();
    }
}

pub(super) fn system_ends(life: &mut Life) {
    if life.disk.now().is_held {
        return;
    }
    // Копия ложится и тогда, когда окно потом остаётся.
    life.ledger.is_set_aside(&life.open);
    let farewell = life.app.end_by_system();
    life.told.push(format!("  {farewell:?}"));
    if farewell == Farewell::Done {
        life.ledger.is_set_aside(&life.open);
        life.is_kept_aside("сеанс кончился");
        life.begins_again();
        return;
    }
    if life.copies.is_held() {
        let late = life.ledger.is_late(life.line, &life.open);
        life.late.push(late);
    }
    let answer = life.dice.pick(&[
        HomelessAnswer::Stay,
        HomelessAnswer::CloseAnyway,
        HomelessAnswer::SaveAs,
    ]);
    life.told.push(format!("  {answer:?}"));
    match answer {
        HomelessAnswer::Stay => {}
        HomelessAnswer::CloseAnyway => {
            life.ledger.is_given_up(&life.open);
            life.closes_without_a_place();
        }
        HomelessAnswer::SaveAs => {
            life.is_saving_everything = true;
            life.ledger.is_asked_to_save(&life.open);
            names_a_place(life);
        }
    }
    life.app.answer_homeless(answer);
}

/// Всё, что было только в памяти, пропало вместе с программой, и винить в этом её нельзя.
fn crash(life: &mut Life) {
    if life.disk.now().is_held {
        return;
    }
    life.ledger.is_given_up(&life.open);
    life.begins_again();
}

/// Вышел срок страховочной копии. Пока файл проекта не отвечает, писарь ждёт его, а о копиях на такой случай есть своя проверка.
fn copy_comes_due(life: &mut Life) {
    if life.disk.now().is_held {
        return;
    }
    life.ledger.is_set_aside(&life.open);
    life.app.save.copy_is_due();
    life.settle();
    life.is_kept_aside("срок вышел");
}

/// Программу убивают, когда она кладёт копию: по сроку или на прощание. Записка без копии, копия без записки, пустой файл — что бы ни осталось, прежнее цело,
/// и предложат его.
fn killed_while_copying(life: &mut Life) {
    if life.disk.now().is_held || life.copies.is_held() {
        return;
    }
    let known: Vec<_> = life.found().into_iter().map(|found| found.path).collect();
    life.copies
        .dies_before(life.dice.pick(&[Step::Copy, Step::Tidy]));
    life.ledger.is_set_aside(&life.open);
    if life.dice.roll(2) == 0 {
        life.app.save.copy_is_due();
        life.settle();
    } else {
        let farewell = life.app.end_by_system();
        life.told.push(format!("  {farewell:?}"));
    }
    // Копия могла и не понадобиться: работа легла в файл или уже лежала в нём.
    life.follow_the_file();
    let is_whole = life.needs_no_copies();
    let found = life.found();
    // Пустой проект от другого пустого не отличить, и чужую прежнюю копию приняли бы за свою новую.
    let has_landed =
        |found: &Found| found.is_copy && found.work == life.open && !known.contains(&found.path);
    if let Some(landed) = found.iter().find(|found| !is_whole && has_landed(found)) {
        // Убили уже после неё: прежнюю убрать не успели, а предлагать должны новую. Легла она туда, где её потом не найти, — об этом сказали бы, но не успели.
        match life.places.will_find(&landed.path) {
            true => life.ledger.owes(life.line, &life.open),
            false => life.ledger.may_be_asked_about(&life.open),
        }
    }
    life.ledger.is_given_up(&life.open);
    life.begins_again();
}

/// Работу записали в файл, а убрать копии не успели: программу убили. Всё, что в них есть, лежит и в файле, и предлагать их нельзя.
fn killed_after_saving(life: &mut Life) {
    let is_hung = life.disk.now().is_held || life.copies.is_held();
    // Пока висит вопрос, запись на него и отвечает: проект тут же сменяется, и это уже другое дело.
    let is_asked = life.app.save.question().is_some();
    if is_hung || is_asked || life.app.save.location().is_none() {
        return;
    }
    let survivors = Survivors::of(life);
    person_saves(life);
    life.settle();
    life.follow_the_file();
    survivors.are_still_there();
    if life.dice.roll(3) == 0 {
        life.will_be_swapped_at_launch();
    }
    life.ledger.is_given_up(&life.open);
    let line = life.line;
    life.begins_again();
    // Молчат они, пока работа лежит в файле. Сотрут её оттуда другие — и копия снова последнее, что есть.
    life.ledger.may_be_asked_again(line);
}

/// Копии, какими их застал сбой.
struct Survivors(Vec<(PathBuf, Vec<u8>, SystemTime)>);

impl Survivors {
    fn of(life: &Life) -> Self {
        let copies = life.found().into_iter().filter(|found| found.is_copy);
        let known = copies.filter_map(|Found { path, .. }| {
            let written_at = fs::metadata(&path).ok()?.modified().ok()?;
            Some((path.clone(), fs::read(&path).ok()?, written_at))
        });
        Self(known.collect())
    }

    /// Возвращает то, чего уже нет. Остальное лежит, как лежало.
    fn are_still_there(&self) {
        for (path, inside, written_at) in &self.0 {
            if path.exists() || fs::write(path, inside).is_err() {
                continue;
            }
            let file = fs::File::options().write(true).open(path).unwrap();
            file.set_modified(*written_at).unwrap();
        }
    }
}

/// Личная папка зависла или ответила. Ответила — тем, кого ждать перестали, пора решить, нужна ли ещё их копия.
fn copies_hang(life: &mut Life) {
    let is_held = !life.copies.is_held();
    life.copies.hangs(is_held);
    if is_held {
        return;
    }
    life.places.wait_for_late_copies();
    life.app.controller.home().wait_until_tidy();
    let disk = life.found();
    for late in std::mem::take(&mut life.late) {
        let lies = disk
            .iter()
            .any(|found| found.is_copy && found.work == *late.work());
        let line = late.line();
        if !lies {
            continue;
        }
        if line == life.line {
            // Новее её надёжной копии у этого проекта нет — теперь предложить должны её.
            life.ledger.owes_late(late);
        } else if life.ledger.was_declined(line) {
            // С проектом расстались раньше, чем она легла: она часть того, от чего отказались, и лежит свой срок.
            life.ledger.declines_late(late);
        } else if life.ledger.owes_anything(line) {
            // Ту работу отложили, а не бросили: опоздавшая копия — одна из её копий.
            life.ledger.owes_late(late);
        } else {
            // Та работа в файле, а опоздавшую забрать не вышло: спросить о ней вправе.
            life.ledger.may_be_asked_about(late.work());
        }
    }
}

fn someone_writes(life: &mut Life) {
    let theirs = encode(&new_work(life)).unwrap();
    is_written_over(life, &theirs);
}

/// Файл записал редактор постарше: формат у него прежний.
fn someone_writes_as_before(life: &mut Life) {
    let theirs = encode(&new_work(life)).unwrap();
    let mut theirs: Value = serde_json::from_slice(&theirs).unwrap();
    theirs["version"] = json!(theirs["version"].as_u64().unwrap() - 1);
    is_written_over(life, &serde_json::to_vec(&theirs).unwrap());
}

pub(super) fn new_work(life: &mut Life) -> Project {
    life.unique += 1;
    let mut theirs = Project::new(Default::default());
    let at = Time::try_from_secs_f64(f64::from(life.unique)).unwrap();
    theirs.add_marker(at).unwrap();
    theirs
}

fn is_written_over(life: &mut Life, theirs: &[u8]) {
    let path = life.file();
    life.told.push(format!("  {}", path.display()));
    let former = life.work_at(&path);
    // Папка могла быть и закрыта.
    if fs::write(&path, theirs).is_ok() {
        is_robbed(life, former);
    }
}

fn another_editor(life: &mut Life) {
    if life.elsewhere.take().is_some() {
        life.told.push("  закрыли".to_owned());
        return;
    }
    let path = life.file();
    let opened = OwnFile::read(&path, &Locks::default());
    life.told
        .push(format!("  {}: {}", path.display(), opened.is_ok()));
    life.elsewhere = opened.ok().map(|(_, file)| file);
}

fn someone_deletes(life: &mut Life) {
    let path = life.file();
    life.told.push(format!("  {}", path.display()));
    let former = life.work_at(&path);
    // Файла могло и не быть.
    if fs::remove_file(path).is_ok() {
        is_robbed(life, former);
    }
}

/// Работу из файла убрал кто-то посторонний. Открыта она и сейчас, и сохранена — о том, что файла не стало, редактор узнать не мог.
fn is_robbed(life: &mut Life, work: Option<Work>) {
    if let Some(work) = work {
        life.ledger.is_taken_by_others(&work);
    }
}

fn person_toggles_autosave(life: &mut Life) {
    life.app.apply_file_choice(FileMenuChoice::ToggleAutosave);
}

fn disk_breaks(life: &mut Life) {
    life.disk.becomes(|now| now.is_broken = !now.is_broken);
}

fn disk_hangs(life: &mut Life) {
    life.disk.becomes(|now| now.is_held = !now.is_held);
}

fn own_folder_closes(life: &mut Life) {
    closes_or_opens(life, &["own", "own/Unsaved projects"]);
}

fn film_folder_closes(life: &mut Life) {
    let name = life.dice.pick(&["one", "two"]);
    closes_or_opens(life, &[name]);
}

fn closes_or_opens(life: &Life, folders: &[&str]) {
    for name in folders {
        let folder = life.folder.file(name);
        if let Ok(known) = fs::metadata(&folder) {
            let mode = (known.permissions().mode() ^ 0o200) & 0o777;
            fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
        }
    }
}

fn program_saves(life: &mut Life) {
    life.ledger.is_asked_to_save(&life.open);
    if life.dice.roll(2) == 0 {
        let _ = life.program("project.save", Value::Null);
        return;
    }
    let path = life.file();
    life.gives_up(&path);
    let input = json!({ "path": path, "if_exists": "replace" });
    let _ = life.program("project.save_as", input);
}

fn program_opens(life: &mut Life) {
    let path = life.file();
    let input = match life.dice.roll(3) {
        0 => json!({ "copy": "newest" }),
        _ if path.exists() => json!({ "path": path }),
        _ => return,
    };
    life.program_replaces("project.open", input);
}

fn program_starts_anew(life: &mut Life) {
    life.program_replaces("project.new", json!({}));
}
