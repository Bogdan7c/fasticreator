use super::*;
use crate::test_support::range;
use std::cell::{Cell, RefCell};

fn path(name: &str) -> PathBuf {
    let own = format!("fasticreator-cutout-{name}-{}", std::process::id());
    let path = std::env::temp_dir().join(own);
    let _ = std::fs::remove_file(&path);
    path
}

/// Круг с мягким краем; размер на восемь не делится.
fn circle(middle: f64) -> Cover {
    let (width, height) = (45, 27);
    let points = (0..width * height).map(|place| {
        let (x, y) = (f64::from(place % width), f64::from(place / width));
        let far = (x - middle).hypot(y - 13.0);
        ((9.0 - far) * 80.0).clamp(0.0, 255.0) as u8
    });
    Cover {
        width,
        height,
        points: points.collect(),
    }
}

#[test]
fn a_cover_survives_packing_to_the_last_point() {
    for cover in [circle(4.0), circle(22.0), circle(44.0), circle(500.0)] {
        let packed = cover.pack();
        assert_eq!(Cover::unpack(45, 27, &packed), Some(cover));
    }
    let packed = circle(22.0).pack();
    assert!(packed.len() < 45 * 27);
    assert_eq!(Cover::unpack(45, 27, &packed[..packed.len() - 1]), None);
    assert_eq!(Cover::unpack(45, 27, &[]), None);
}

#[test]
fn frames_are_seen_while_the_film_is_still_written() {
    let path = path("live");
    assert!(OpenFilm::open(&path).is_none());
    let mut writer = FilmWriter::open(&path, &|| true).unwrap();
    let mut film = OpenFilm::open(&path).unwrap();
    let moment = |seconds| range(seconds, 9.0).start;
    assert_eq!(film.cover_at(moment(1.0)), Ok(None));
    // Кадры приходят от середины в обе стороны.
    writer.add(range(1.0, 1.5), &circle(10.0)).unwrap();
    writer.add(range(0.5, 1.0), &circle(5.0)).unwrap();
    assert!(film.catch_up());
    assert_eq!(film.cover_at(moment(1.2)), Ok(Some(circle(10.0))));
    assert_eq!(film.seen_at(moment(0.7)), Some(range(0.5, 1.0)));
    // Дырка — это «ещё не готово», а не соседний кадр.
    assert_eq!(film.cover_at(moment(1.5)), Ok(None));
    assert_eq!(film.cover_at(moment(0.2)), Ok(None));
    assert!(film.covers(range(0.6, 1.5)) && !film.covers(range(0.6, 1.6)));
    // Второй раз тот же кадр: виден новый.
    writer.add(range(1.0, 1.5), &circle(30.0)).unwrap();
    assert!(film.catch_up());
    assert_eq!(film.cover_at(moment(1.0)), Ok(Some(circle(30.0))));
    // Файл кончился с обеих сторон.
    writer.stretch(moment(1.0), AFTER_ALL).unwrap();
    writer.stretch(moment(0.5), BEFORE_ALL).unwrap();
    assert!(film.catch_up());
    assert!(film.covers(range(0.0, 1000.0)));
    assert_eq!(film.cover_at(moment(0.0)), Ok(Some(circle(5.0))));
    assert_eq!(film.cover_at(moment(0.6)), Ok(Some(circle(5.0))));
    std::fs::remove_file(path).unwrap();
}

/// Пишет кто-то один, и остальные его ждут: отпустил — берутся сами. Не отпускает — ждут не вечно, а кому плёнка больше не нужна, уходит сразу.
#[test]
fn a_film_is_waited_for_but_not_forever() {
    let path = path("busy");
    let busy = || Some(EngineError::FilmBusy(path.clone()));
    let within = |patience, is_wanted: IsWanted<'_>| {
        FilmWriter::open_within(&path, is_wanted, Duration::from_millis(patience))
    };
    let mut writer = FilmWriter::open(&path, &|| true).unwrap();
    writer.add(range(0.0, 1.0), &circle(10.0)).unwrap();
    assert_eq!(within(0, &|| true).err(), busy());
    assert_eq!(within(50, &|| true).err(), busy());
    let left = within(60_000, &|| false).err();
    assert_eq!(left, Some(EngineError::Cancelled));
    // Работу отложили надолго, а срок у того, кто держит, свой: паузу в него не считают.
    let asked = Cell::new(0);
    let slow = || {
        asked.set(asked.get() + 1);
        std::thread::sleep(Duration::from_millis(60));
        true
    };
    assert_eq!(within(50, &slow).err(), busy());
    assert!(asked.get() > 1, "пауза съела весь срок");

    let mut held = Some(writer);
    let asked = Cell::new(0);
    let lets_go = || {
        asked.set(asked.get() + 1);
        if asked.get() == 3 {
            held.take();
        }
        true
    };
    let lets_go = RefCell::new(lets_go);
    let next = within(60_000, &|| (lets_go.borrow_mut())()).unwrap();
    assert!(next.covers(range(0.0, 1.0)), "готовое осталось");
    std::fs::remove_file(path).unwrap();
}

/// Испортился один кадр: читателю он ошибка, а не дырка, соседние целы, и файл никто не трогает. Кто сверил плёнку, тот о нём забыл, а переписанный снова виден.
#[test]
fn a_spoiled_frame_is_told_from_a_missing_one_and_written_again() {
    let path = path("spoiled");
    let mut writer = FilmWriter::open(&path, &|| true).unwrap();
    for second in 0..3 {
        let seen = range(f64::from(second), f64::from(second + 1));
        writer.add(seen, &circle(10.0)).unwrap();
    }
    let length = circle(10.0).pack().len() + HEADER;
    let spoiled = MARK.len() + length + HEADER + 5;
    writer.file.write_all_at(&[77, 78], spoiled as u64).unwrap();
    let moment = |second: f64| range(second, 9.0).start;
    let mut film = OpenFilm::open(&path).unwrap();
    let damaged = Err(EngineError::FilmDamaged(path.clone()));
    assert_eq!(film.cover_at(moment(1.5)), damaged);
    assert_eq!(film.cover_at(moment(0.5)), Ok(Some(circle(10.0))));
    assert!(path.exists());
    // Оглавлению порча не видна.
    assert!(film.covers(range(0.0, 3.0)));
    let left = film.forget_damaged(range(0.0, 3.0), &|| false).err();
    assert_eq!(left, Some(EngineError::Cancelled));
    assert_eq!(
        film.forget_damaged(range(2.1, 3.0), &|| true)
            .unwrap()
            .len(),
        0
    );
    let found = film.forget_damaged(range(0.0, 3.0), &|| true).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(film.cover_at(moment(1.5)), Ok(None));
    assert!(!film.covers(range(0.0, 3.0)) && film.covers(range(2.0, 3.0)));

    writer.forget(&found);
    assert!(!writer.has(moment(1.5)));
    writer.add(range(1.0, 2.0), &circle(20.0)).unwrap();
    writer.forget(&found);
    assert!(writer.has(moment(1.5)), "переписанный — уже другой");
    assert!(film.catch_up());
    assert_eq!(film.cover_at(moment(1.5)), Ok(Some(circle(20.0))));
    let mut fresh = OpenFilm::open(&path).unwrap();
    let found = fresh.forget_damaged(range(0.0, 3.0), &|| true).unwrap();
    assert!(found.is_empty(), "прежний больше не виден");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn work_goes_on_after_a_crash_in_the_middle_of_a_frame() {
    let path = path("crash");
    let mut writer = FilmWriter::open(&path, &|| true).unwrap();
    writer.add(range(0.0, 1.0), &circle(10.0)).unwrap();
    writer.add(range(1.0, 2.0), &circle(20.0)).unwrap();
    drop(writer);
    let whole = std::fs::metadata(&path).unwrap().len();
    let file = File::options().write(true).open(&path).unwrap();
    file.set_len(whole - 5).unwrap();
    let film = OpenFilm::open(&path).unwrap();
    assert!(film.covers(range(0.0, 1.0)) && !film.covers(range(0.0, 1.1)));
    let mut writer = FilmWriter::open(&path, &|| true).unwrap();
    assert!(writer.has(range(0.5, 1.0).start) && !writer.has(range(1.5, 2.0).start));
    writer.add(range(1.0, 2.0), &circle(20.0)).unwrap();
    assert!(writer.covers(range(0.0, 2.0)));
    drop(writer);
    // Чужой или испорченный файл: читать нечего, писать начинаем заново.
    std::fs::write(&path, b"something else entirely").unwrap();
    assert!(OpenFilm::open(&path).is_none());
    assert!(path.exists(), "убирает её только тот, кто пишет");
    let writer = FilmWriter::open(&path, &|| true).unwrap();
    assert!(!writer.has(range(0.5, 1.0).start));
    std::fs::remove_file(path).unwrap();
}

/// Плёнку обрезали. Была ли она дописана, она сама не знает, и о кадре, которого теперь нет, говорят прямо: иначе маска числилась бы готовой, а предмета на кадре не было бы.
#[test]
fn a_frame_that_was_cut_off_is_damage_and_not_a_gap() {
    let path = path("cut-short");
    let frames = [range(0.0, 1.0), range(1.0, 2.0), range(2.0, 3.0)];
    let mut ends = Vec::new();
    {
        let mut writer = FilmWriter::open(&path, &|| true).unwrap();
        for seen in frames {
            writer.add(seen, &circle(10.0)).unwrap();
            ends.push(std::fs::metadata(&path).unwrap().len());
        }
    }
    let cut = |to: u64| {
        let file = File::options().write(true).open(&path).unwrap();
        file.set_len(to).unwrap();
    };
    let [early, late] = [1.5, 2.5].map(|at| range(at, 9.0).start);
    let damaged = Err(EngineError::FilmDamaged(path.clone()));
    let mut watched = OpenFilm::open(&path).unwrap();
    for to in [ends[2] - 3, ends[1] + 5] {
        cut(to);
        let fresh = OpenFilm::open(&path).unwrap();
        assert_eq!(fresh.cover_at(late), damaged);
        assert!(fresh.cover_at(early).unwrap().is_some(), "остальные целы");
    }
    // Обрезали ровно по кадру: новому читателю этого не увидеть, а тот, кто плёнку смотрел, помнит, что она была длиннее.
    cut(ends[1]);
    assert_eq!(OpenFilm::open(&path).unwrap().cover_at(late), Ok(None));
    assert!(watched.catch_up());
    assert_eq!(watched.cover_at(late), damaged);

    let mut writer = FilmWriter::open(&path, &|| true).unwrap();
    writer.add(frames[2], &circle(20.0)).unwrap();
    assert!(watched.catch_up());
    assert_eq!(watched.cover_at(late), Ok(Some(circle(20.0))));
    std::fs::remove_file(path).unwrap();
}
