//! Что случается с файлами помимо редактора: облако возвращает старую версию в самый неудобный миг, диск портит один знак, кто-то стирает копию, компьютер перезагружают.
use super::*;
use crate::project_file::encode;

/// Работу записали, и копии вот-вот уберут. Пока диск подтверждает, что файл до него дошёл, на его месте оказывается чужое: копия теперь — последнее, что есть.
pub(super) fn swapped_while_the_disk_is_asked(life: &mut Life) {
    let is_busy = life.disk.now().is_held || life.copies.is_held() || life.app.save.is_waiting();
    let Some(own) = life.app.controller.home().path().filter(|_| !is_busy) else {
        return;
    };
    if life.dice.roll(2) == 0 {
        acts::person_edits(life);
    }
    life.app.save.copy_is_due();
    life.ledger.is_set_aside(&life.open);
    life.settle();
    life.is_kept_aside("срок вышел");
    let saved = life.open.clone();
    let theirs = someones(life);
    life.copies.will_swap(Some((own.clone(), theirs)));
    acts::person_saves(life);
    life.settle();
    if life.copies.will_swap(None) {
        life.told.push(format!("  подменили {}", own.display()));
        life.ledger.is_taken_by_others(&saved);
    }
}

fn someones(life: &mut Life) -> Vec<u8> {
    encode(&acts::new_work(life)).unwrap()
}

/// В одной из копий испортился один знак одной отметки. Сама работа цела, и пропасть она от этого не вправе.
pub(super) fn a_mark_is_damaged(life: &mut Life) {
    const OPENING: &str = "\"opening\"";
    let copies: Vec<_> = life
        .found()
        .into_iter()
        .filter(|found| found.is_copy)
        .collect();
    if copies.is_empty() {
        return;
    }
    let path = &copies[life.dice.roll(copies.len())].path;
    let text = fs::read_to_string(path).unwrap();
    let marks: Vec<_> = text
        .match_indices(OPENING)
        .map(|(at, _)| at + OPENING.len())
        .collect();
    if marks.is_empty() {
        return;
    }
    let mark = marks[life.dice.roll(marks.len())];
    let digits = text[mark..].char_indices();
    let digits: Vec<_> = digits
        .skip_while(|(_, sign)| !sign.is_ascii_hexdigit())
        .take_while(|(_, sign)| sign.is_ascii_hexdigit())
        .map(|(at, _)| mark + at)
        .collect();
    let digit = digits[life.dice.roll(digits.len())];
    let mut spoilt = text.into_bytes();
    spoilt[digit] = b'z';
    let written_at = fs::metadata(path).unwrap().modified().unwrap();
    // Папка могла быть и закрыта, но сам файл при этом пишется.
    if fs::write(path, spoilt).is_err() {
        return;
    }
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(written_at).unwrap();
    life.told.push(format!("  {}", path.display()));
    life.ledger.may_be_asked_about_any();
}

/// Копию стёрли: уборщик диска, соседняя программа или сам человек.
pub(super) fn someone_removes_a_copy(life: &mut Life) {
    let found = life.found();
    let copies: Vec<_> = found.iter().filter(|found| found.is_copy).collect();
    if copies.is_empty() {
        return;
    }
    let gone = copies[life.dice.roll(copies.len())];
    if fs::remove_file(&gone.path).is_err() {
        return;
    }
    life.told.push(format!("  {}", gone.path.display()));
    // Файл проекта копии не заменит: сотрут и его — предложить будет нечего.
    let is_there =
        |other: &&Found| other.is_copy && other.work == gone.work && other.path != gone.path;
    if !found.iter().any(|other| is_there(&other)) {
        life.ledger.loses_the_last_copy(&gone.work);
    }
    // С ней могли сидеть в соседнем окне, и о второй такой же молчали из-за неё.
    life.ledger.may_be_asked_about(&gone.work);
}

/// Питание пропало или компьютер перезагрузили. Что лежало в памяти, пропало, а копия на диске теперь — последнее, что есть, и о ней обязаны спросить.
pub(super) fn restarts(life: &mut Life) {
    // Перезагрузка кончает и соседнее окно, а о нём модель судит, только когда за него сядут.
    if life.other.is_some() || life.disk.now().is_held {
        return;
    }
    life.ledger.is_given_up(&life.open);
    life.copies.dies();
    life.places.wait_for_late_copies();
    life.app.controller.home().wait_until_tidy();
    let (lost, left): (Vec<_>, Vec<_>) = life
        .found()
        .into_iter()
        .partition(|found| is_in_memory(&found.path));
    for found in &lost {
        life.ledger.is_taken_by_others(&found.work);
    }
    let memory = life.folder.file(IN_MEMORY);
    fs::remove_dir_all(&memory).unwrap();
    fs::create_dir(&memory).unwrap();
    life.ledger.survives_a_restart(&left);
    life.begins_again();
}

impl Life {
    /// Следующий запуск спросит диск о файле, в котором лежит работа копий, и в этот миг файл подменят.
    pub(super) fn will_be_swapped_at_launch(&mut self) {
        let own = self.app.controller.home().path();
        let Some(own) = own.filter(|own| is_open(own.parent().unwrap())) else {
            return;
        };
        self.told
            .push(format!("  при запуске подменят {}", own.display()));
        self.swap_at_launch = Some((own, someones(self)));
    }

    /// Запуск прибрал за прошлым. Успели ли подменить файл, знает диск: копий, о которых стоило спрашивать, могло и не быть.
    pub(super) fn was_swapped_at_launch(&mut self, file: &Path) {
        let saved = self.work_at(file);
        self.places.wait_until_tidied();
        if self.copies.will_swap(None) {
            self.told.push("  подменили".to_owned());
            // Что лежало в файле до этого, знает только прошлый запуск: оно и было открыто.
            self.ledger.is_taken_by_others(&self.open.clone());
            if let Some(saved) = saved {
                self.ledger.is_taken_by_others(&saved);
            }
            self.ledger.may_be_asked_about_any();
        }
    }
}
