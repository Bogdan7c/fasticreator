//! Неприятные пути и время настоящей дорогой: служба без окна и чужая программа за локальным каналом открывают, сохраняют,
//! берегут копию, берут файл в проект и отдают звук там, где имена не из латиницы, длинные, с пробелами и значками, через
//! ссылки, рядом с другими программами и при переведённых часах.
//!
//! Файловые системы различаются: где-то имена с разным регистром или разной записью букв — один файл. Проверки это выясняют на
//! месте и говорят, что проверили.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::{
    Client, Error,
    protocol::{Place, VariantId},
};
use document::project_file::load_document;
use media_engine::test_support::media;
use serde_json::{Value, json};
use service::*;
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// Кириллица, японский, значок из нескольких знаков, буква составная и разложенная, пробелы подряд.
const STRANGE: &str = "Мой фильм — 写真 👨‍👩‍👧 é e\u{301}  два пробела";

fn place() -> Place {
    Place::root(VariantId(1))
}

fn save_as(client: &Client, path: &Path) -> Result<Value, Error> {
    client.act("project.save_as", json!({ "path": path }))
}

fn open(client: &Client, path: &Path) -> Result<Value, Error> {
    let work = client.situation().unwrap().work;
    client.act(
        "project.open",
        json!({ "path": path, "unsaved": "discard", "work": work }),
    )
}

/// Программа, которой доверили правки и эту папку.
fn helper(machine: &Machine, folder: &Path) -> (String, String) {
    let folder = folder.to_str().unwrap();
    machine.connector(&["--level", "edit", "--folder", folder])
}

/// Причина отказа по её постоянному имени.
fn reason<T: std::fmt::Debug>(answer: Result<T, Error>) -> String {
    let error = answer.expect_err("должны отказать");
    error.reason().unwrap_or_default().to_owned()
}

/// Служба, которая не смогла записать работу в файл проекта, кончается неуспехом и говорит, где сберегла копию: сценарий не
/// должен принять такой конец за записанный.
fn stop_unsaved(service: Service) -> String {
    let output = service.stop();
    assert!(!output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("does not have the last changes"), "{said}");
    said
}

/// Видит ли эта файловая система такие два имени как один файл. Проверяется на месте, а не по названию системы.
fn is_one_file(folder: &Path, one: &str, other: &str) -> bool {
    let probe = folder.join(one);
    fs::write(&probe, "probe").unwrap();
    let is_one = fs::metadata(folder.join(other)).is_ok();
    fs::remove_file(probe).unwrap();
    is_one
}

/// Имена файлов в папке байт в байт, без служебных с точкой.
fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

/// Открыть, сохранить, сохранить копией под другим именем и открыть заново: имена остаются какими назвали, до байта, а работа
/// в них.
#[test]
fn strange_names_are_kept_to_the_byte() {
    let machine = Machine::new("serve-names");
    let folder = machine.0.file(STRANGE);
    fs::create_dir(&folder).unwrap();
    let helper = helper(&machine, &folder);
    let original = folder.join(format!("{STRANGE} №1.fcreator"));
    let copy = folder.join("Копия 🎬.fcreator");
    fs::copy(machine.film(), &original).unwrap();
    let service = machine.serve(Some(&original));
    let client = service.connect(&helper).unwrap();
    let before = markers_in(&original);
    mark(&client, "1s").unwrap();
    client.act("project.save", json!({})).unwrap();
    assert_eq!(markers_in(&original), before + 1);
    save_as(&client, &copy).unwrap();
    mark(&client, "2s").unwrap();
    client.act("project.save", json!({})).unwrap();
    assert_eq!(markers_in(&copy), before + 2);
    assert_eq!(markers_in(&original), before + 1, "первый файл не тронут");
    // Ни второго «того же» имени, ни переписанного.
    let mut expected = vec![
        format!("{STRANGE} №1.fcreator"),
        "Копия 🎬.fcreator".to_owned(),
    ];
    expected.sort();
    assert_eq!(names(&folder), expected);
    // Открытое заново — то самое, что лежало под этим именем: сохранённое в третий файл несёт его метки, а не метки копии.
    open(&client, &original).unwrap();
    let third = folder.join("Третий.fcreator");
    save_as(&client, &third).unwrap();
    assert_eq!(markers_in(&third), before + 1);
    assert!(service.stop().status.success());
}

/// Две записи одной буквы — составная и разложенная — и разный регистр: где система различает, это два проекта, где не
/// различает, второе имя не заменяет первое молча.
#[test]
fn look_alike_names_are_two_files_only_where_the_system_says_so() {
    let machine = Machine::new("serve-lookalike");
    let folder = machine.0.file("папка");
    fs::create_dir(&folder).unwrap();
    let helper = helper(&machine, &folder);
    let service = machine.serve(None);
    let client = service.connect(&helper).unwrap();
    for (what, one, other, at) in [
        (
            "буква с ударением",
            "é.fcreator",
            "e\u{301}.fcreator",
            ["1s", "2s"],
        ),
        ("регистр", "Film.fcreator", "film.fcreator", ["3s", "4s"]),
    ] {
        let is_one = is_one_file(&folder, one, other);
        eprintln!(
            "{what}: файловая система {}различает",
            if is_one { "не " } else { "" }
        );
        let (one, other) = (folder.join(one), folder.join(other));
        mark(&client, at[0]).unwrap();
        save_as(&client, &one).unwrap();
        let first = markers_in(&one);
        mark(&client, at[1]).unwrap();
        // Где имена — один файл, это нынешний проект, и запись в него законна.
        save_as(&client, &other).unwrap();
        let expected = if is_one {
            (first + 1, first + 1)
        } else {
            (first, first + 1)
        };
        assert_eq!((markers_in(&one), markers_in(&other)), expected);
    }
}

/// Самое длинное имя, какое берёт файловая система: 255 байт. Соседние имена — черновик записи, замок, записка копии — ещё
/// длиннее, и без укорачивания проект не записывался бы вовсе, а открытый дважды не был бы заперт. Здесь он сохраняется,
/// не даёт второму редактору писать поверх, а когда записать в него нельзя, копия с запиской ложится в личную папку.
#[test]
fn the_longest_name_is_saved_and_a_copy_of_it_is_kept() {
    let machine = Machine::on_disk("serve-long");
    let folder = machine.0.file("папка");
    fs::create_dir(&folder).unwrap();
    let helper = helper(&machine, &folder);
    // 123 буквы по два байта и «.fcreator» — ровно 255 байт.
    let long = folder.join(format!("{}.fcreator", "Д".repeat(123)));
    assert_eq!(long.file_name().unwrap().len(), 255);
    let service = machine.serve(None);
    let client = service.connect(&helper).unwrap();
    mark(&client, "1s").unwrap();
    save_as(&client, &long).unwrap();
    mark(&client, "2s").unwrap();
    client.act("project.save", json!({})).unwrap();
    assert_eq!(markers_in(&long), 2);
    assert!(service.stop().status.success());

    let service = machine.serve(Some(&long));
    let client = service.connect(&helper).unwrap();
    let second_home = Machine::on_disk("serve-long-second");
    let other = second_home.connector(&["--level", "edit"]);
    let second = second_home.serve(Some(&long));
    let late = second.connect(&other).unwrap();
    mark(&late, "4s").unwrap();
    assert_eq!(
        reason(late.act("project.save", json!({}))),
        "file.open_elsewhere",
        "длинное имя тоже запирается"
    );
    stop_unsaved(second);
    mark(&client, "3s").unwrap();
    // Чужая программа переписала файл: своё в него не положить, и работа уходит в копию.
    fs::write(&long, "чужая работа").unwrap();
    assert_eq!(
        reason(client.act("project.save", json!({}))),
        "file.changed_outside"
    );
    let said = stop_unsaved(service);
    assert_eq!(fs::read(&long).unwrap(), "чужая работа".as_bytes());
    let copies = copies_of(&machine);
    assert_eq!(copies.len(), 1, "{said}");
    assert_eq!(markers_in(&copies[0]), 3);
    // Что это копия, сказано в ней самой, под каким бы укороченным именем она ни лежала: по этому следующий запуск о ней и спросит.
    let head = document::project_file::Head::read(&copies[0]).unwrap();
    assert!(head.label_at(&copies[0]).is_some(), "{said}");
}

/// Проект, открытый по ссылке, пишется в сам файл, и ссылка остаётся ссылкой. Ссылка из разрешённой папки наружу прав не даёт
/// ни на запись, ни на чтение.
#[test]
fn links_lead_to_the_file_and_never_out_of_the_folder() {
    let machine = Machine::new("serve-links");
    let allowed = machine.0.file("разрешено");
    let outside = machine.0.file("вне");
    for folder in [&allowed, &outside] {
        fs::create_dir(folder).unwrap();
    }
    let helper = helper(&machine, &allowed);
    let film = allowed.join("фильм.fcreator");
    fs::copy(machine.film(), &film).unwrap();
    let link = allowed.join("ярлык 🔗.fcreator");
    symlink(&film, &link).unwrap();
    let before = markers_in(&film);
    let service = machine.serve(Some(&link));
    let client = service.connect(&helper).unwrap();
    mark(&client, "1s").unwrap();
    client.act("project.save", json!({})).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(markers_in(&film), before + 1);

    symlink(&outside, allowed.join("наружу")).unwrap();
    let out = allowed.join("наружу/чужой.fcreator");
    assert_eq!(reason(save_as(&client, &out)), "right.outside_folders");
    fs::copy(&film, outside.join("чужой.fcreator")).unwrap();
    assert_eq!(reason(open(&client, &out)), "right.outside_folders");
    assert_eq!(names(&outside), ["чужой.fcreator"], "наружу не записано");
    assert!(service.stop().status.success());
}

/// Тот же файл открыт второй службой: она в него не пишет и говорит почему, а первая работает как прежде.
#[test]
fn a_file_held_by_another_editor_is_not_written_over() {
    let machine = Machine::new("serve-held");
    let film = machine.film();
    let second_home = Machine::on_disk("serve-held-second");
    let helper = machine.connector(&["--level", "edit"]);
    let other = second_home.connector(&["--level", "edit"]);
    let before = markers_in(&film);
    let service = machine.serve(Some(&film));
    let holder = service.connect(&helper).unwrap();
    let second = second_home.serve(Some(&film));
    let late = second.connect(&other).unwrap();
    mark(&late, "1s").unwrap();
    assert_eq!(
        reason(late.act("project.save", json!({}))),
        "file.open_elsewhere"
    );
    mark(&holder, "2s").unwrap();
    holder.act("project.save", json!({})).unwrap();
    assert_eq!(markers_in(&film), before + 1);
    // Работа второй при конце тоже не пропадает: она в её копии.
    let said = stop_unsaved(second);
    let copies = copies_of(&second_home);
    assert_eq!(copies.len(), 1, "{said}");
    assert_eq!(markers_in(&copies[0]), before + 1);
    assert_eq!(markers_in(&film), before + 1);
    assert!(service.stop().status.success());
}

fn set_written(path: &Path, when: SystemTime) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(when).unwrap();
}

/// Часы перевели назад: у файла, который записали мы, время «из будущего», а чужая запись может нести время раньше нашего.
/// Узнают чужое по содержимому, а не по времени.
#[test]
fn a_clock_turned_back_changes_nothing() {
    let machine = Machine::on_disk("serve-clock");
    let helper = machine.connector(&["--level", "edit"]);
    let film = machine.film();
    let before = markers_in(&film);
    let service = machine.serve(Some(&film));
    let client = service.connect(&helper).unwrap();
    let day = Duration::from_secs(24 * 3600);
    mark(&client, "1s").unwrap();
    client.act("project.save", json!({})).unwrap();
    // Свой файл «из будущего» — всё ещё свой.
    set_written(&film, SystemTime::now() + 365 * day);
    mark(&client, "2s").unwrap();
    client.act("project.save", json!({})).unwrap();
    assert_eq!(markers_in(&film), before + 2);
    // Чужая запись со временем из прошлого всё равно чужая.
    fs::write(&film, "чужая работа").unwrap();
    set_written(&film, SystemTime::UNIX_EPOCH + day);
    mark(&client, "3s").unwrap();
    assert_eq!(
        reason(client.act("project.save", json!({}))),
        "file.changed_outside"
    );
    assert_eq!(fs::read(&film).unwrap(), "чужая работа".as_bytes());
    let said = stop_unsaved(service);
    let copies = copies_of(&machine);
    assert_eq!(copies.len(), 1, "{said}");
    assert_eq!(markers_in(&copies[0]), before + 3);
}

/// Секунда ровного тона, положенная в проект под таким именем.
fn tone_at(path: &Path, frequency: u32) {
    let made = media(
        &format!("serve-paths-{frequency}.wav"),
        &format!(
            "-f lavfi -i sine=frequency={frequency}:duration=1:sample_rate=48000 -c:a pcm_s16le"
        ),
    );
    fs::copy(made, path).unwrap();
}

/// Файл с разложенной буквой и значками в имени берут в проект, ставят на дорожку и слышат. Одноимённый на вид файл с составной
/// буквой и тишиной при этом не подменяет его: путь не переписывают на «похожий».
#[test]
fn a_source_with_a_strange_name_is_imported_and_heard() {
    let machine = Machine::new("serve-import");
    let folder = machine.0.file(STRANGE);
    fs::create_dir(&folder).unwrap();
    let decomposed = folder.join("Голос e\u{301} 🎤.wav");
    tone_at(&decomposed, 440);
    if !is_one_file(&folder, "пробе é", "пробе e\u{301}") {
        let silent = media(
            "serve-paths-silence.wav",
            "-f lavfi -i anullsrc=r=48000:cl=mono -t 1 -c:a pcm_s16le",
        );
        fs::copy(silent, folder.join("Голос é 🎤.wav")).unwrap();
    }
    let helper = helper(&machine, &folder);
    let service = machine.serve_on_a_card(None);
    let client = service.connect(&helper).unwrap();
    let file = json!({
        "name": "Голос", "path": decomposed, "has_audio": true, "duration": "1s",
    });
    let revision = client.situation().unwrap().revision;
    let edit = client.edit(place(), revision);
    let edit = edit.command("media.add", json!({ "file": file }));
    edit.send().unwrap();
    let mut pages = client.pages("media.list", json!({}), place());
    let added = pages.next().unwrap().unwrap().items[0].clone();
    let revision = client.situation().unwrap().revision;
    let put = json!({ "material": { "media": added["media"] }, "way": "append", "at": "0s" });
    let edit = client.edit(place(), revision);
    edit.command("material.place", put).send().unwrap();
    let asked = json!({ "first_frame": 4_800, "frames": 4_800 });
    let sound = client.sound(asked, place()).unwrap();
    let loudest = sound
        .samples
        .iter()
        .fold(0.0_f32, |most, own| most.max(own.abs()));
    assert!(loudest > 0.05, "{loudest}");
    // Путь в файле проекта тот же, до байта.
    let kept = folder.join("проект.fcreator");
    save_as(&client, &kept).unwrap();
    let project = load_document(&kept).unwrap().document;
    let path = project.media_sources()[0].asset_path().unwrap().to_owned();
    assert_eq!(PathBuf::from(path), decomposed.canonicalize().unwrap());
    assert!(service.stop().status.success());
}

/// Имя сокета у системы короткое. Дом с длинным неанглийским путём не даёт открыть канал, и служба говорит об этом словами, а
/// не системной бессмыслицей; дом с обычным — открывает и отвечает.
#[test]
fn a_channel_in_a_long_strange_folder_says_what_is_wrong() {
    let long = Machine::new(&format!("serve-{}", "длинно ".repeat(12)));
    let mut command = long.command();
    let output = command.arg("--serve").output().unwrap();
    assert!(!output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("choose a shorter folder"), "{said}");

    let strange = Machine::new("serve-дом 🏠");
    let helper = strange.connector(&["--level", "edit"]);
    let service = strange.serve(None);
    service.connect(&helper).unwrap().situation().unwrap();
    assert!(service.stop().status.success());
}

/// Вывод в папку с именем не из латиницы: права проверены по настоящему пути, а не по тому, как его назвали. Дальше проверяется
/// сам отрезок, то есть до кодера просьба дошла; ссылка из этой папки наружу права не даёт.
#[test]
fn an_export_folder_with_a_strange_name_is_checked_for_real() {
    let machine = Machine::new("serve-export-folder");
    let folder = machine.0.file(STRANGE);
    let outside = machine.0.file("вне");
    for own in [&folder, &outside] {
        fs::create_dir(own).unwrap();
    }
    let allowed = folder.to_str().unwrap();
    let trusted = machine.connector(&["--level", "edit", "--folder", allowed, "--export"]);
    let service = machine.serve(Some(&machine.film()));
    let client = service.connect(&trusted).unwrap();
    let past_the_end = json!({ "start": "1000s", "end": "1001s" });
    let ask = |path: PathBuf| {
        let input = json!({ "path": path, "range": past_the_end });
        reason(client.export(input))
    };
    assert_eq!(ask(folder.join("ролик 🎬.mp4")), "export.outside");
    symlink(&outside, folder.join("наружу")).unwrap();
    assert_eq!(
        ask(folder.join("наружу/ролик.mp4")),
        "right.outside_folders"
    );
    assert_eq!(names(&outside), Vec::<String>::new());
    assert!(service.stop().status.success());
}
