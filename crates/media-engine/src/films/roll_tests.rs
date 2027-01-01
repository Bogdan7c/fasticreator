//! Несколько файлов под одним кодером. Кодер здесь процессорный, поэтому проверять можно на программной видеокарте.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::{
    films::{
        processor_coders,
        tests::{SIDE, color, picture},
    },
    test_support::gpu,
};
use std::{path::PathBuf, process::Command};

/// Кодер и как часто он ставит опорные кадры сам. У первых опорный каждый, а последний опирается на соседей, отдаёт кадры с опозданием и опорный поставит только по просьбе.
const CODERS: [(&str, u32); 4] = [
    ("ffv1", 1),
    ("mjpeg", 1),
    ("prores_ks", 1),
    ("libx264", RARELY),
];

/// За проверку столько кадров не бывает.
const RARELY: u32 = 10_000;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let own = format!("fasticreator-roll-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(own);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn files(&self) -> usize {
        std::fs::read_dir(&self.0).unwrap().count()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Не убралась — не беда: это временная папка.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn roll((coder, key_every): (&str, u32)) -> FilmRoll {
    FilmRoll::plain(gpu(), SIDE, coder, key_every).unwrap()
}

/// Ролик показывает ровно эти картинки: ни одной чужой в начале и ни одной лишней в конце. Читает его сторонняя программа, с первого байта.
fn shows(path: &Path, frames: &[usize]) {
    let read = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    let complaints = String::from_utf8_lossy(&read.stderr);
    assert!(complaints.is_empty(), "{complaints}");
    let (width, height) = (SIDE.width as usize, SIDE.height as usize);
    let pictures: Vec<_> = read.stdout.chunks(width * height * 3).collect();
    assert_eq!(pictures.len(), frames.len(), "{}", path.display());
    for (shown, frame) in pictures.into_iter().zip(frames) {
        for (column, row) in [(40, 40), (160, 96), (300, 170)] {
            let found = &shown[(row * width + column) * 3..][..3];
            let wanted = color(*frame, column as u32, row as u32);
            let is_close = found
                .iter()
                .zip(wanted)
                .all(|(one, own)| one.abs_diff(own) <= 6);
            assert!(is_close, "{frame}: {found:?} {wanted:?}");
        }
    }
}

/// Три файла подряд из-под одного кодера читаются каждый сам по себе, и в каждом только свои кадры.
#[test]
fn files_change_under_one_coder() {
    let known = processor_coders();
    let coders = CODERS
        .into_iter()
        .filter(|(name, _)| known.iter().any(|own| own.name == *name));
    for coder in coders {
        let folder = Folder::new(coder.0);
        let mut roll = roll(coder);
        let parts: [&[usize]; 3] = [&[0, 1, 2, 3, 4, 5], &[9], &[6, 2, 7, 1]];
        let paths = [0, 1, 2].map(|part| folder.0.join(format!("part-{part}")));
        for (path, frames) in paths.iter().zip(parts) {
            roll.begin(path).unwrap();
            for frame in frames {
                roll.add(&picture(*frame)).unwrap();
                assert!(!path.exists(), "недописанный файл не виден");
            }
            roll.end().unwrap();
            // Готовый кусок виден сразу, а кодер ещё открыт.
            shows(path, frames);
        }
        roll.finish().unwrap();
        assert_eq!(folder.files(), 3, "{}", coder.0);
    }
}

/// MOV эти кодеки обещает, а на заголовке отказывает. Ролик лежит там, где их и правда пишут, и любая программа видит в нём те же цвета.
#[test]
fn what_mov_only_promises_is_written_elsewhere() {
    let known = processor_coders();
    for name in ["libvpx", "libvpx-vp9", "libsvtav1"] {
        if !known.iter().any(|own| own.name == name) {
            continue;
        }
        let folder = Folder::new(name);
        let path = folder.0.join("film");
        let mut roll = roll((name, RARELY));
        roll.begin(&path).unwrap();
        for frame in 0..5 {
            roll.add(&picture(frame)).unwrap();
        }
        roll.finish().unwrap();
        shows(&path, &[0, 1, 2, 3, 4]);
    }
}

/// Кусок бросили на полпути: от него ничего не осталось, а следующий цел.
#[test]
fn an_abandoned_film_leaves_nothing_and_harms_nobody() {
    let folder = Folder::new("abandoned");
    let mut roll = roll(("libx264", RARELY));
    let [first, second] = ["first", "second"].map(|name| folder.0.join(name));
    roll.begin(&first).unwrap();
    for frame in 0..5 {
        roll.add(&picture(frame)).unwrap();
    }
    roll.abandon();
    assert_eq!(folder.files(), 0);
    roll.begin(&second).unwrap();
    for frame in [8, 3] {
        roll.add(&picture(frame)).unwrap();
    }
    roll.end().unwrap();
    shows(&second, &[8, 3]);
    roll.finish().unwrap();
    assert_eq!(folder.files(), 1);
}

/// Дописывая, кодер говорит о каждом отданном кадре: у медленного впереди почти вся работа. Велели бросить — файла под своим именем нет.
#[test]
fn the_end_of_a_film_is_told_frame_by_frame() {
    let folder = Folder::new("ending");
    let begun = |name: &str| {
        let (mut roll, path) = (roll(("libx264", RARELY)), folder.0.join(name));
        roll.begin(&path).unwrap();
        for frame in 0..5 {
            roll.add(&picture(frame)).unwrap();
        }
        (roll, path)
    };
    let (whole, path) = begun("whole");
    let mut told = 0;
    let finished = whole.finish_in_steps(&mut || {
        told += 1;
        Ok(())
    });
    finished.unwrap();
    assert!((1..=5).contains(&told), "{told}");
    shows(&path, &[0, 1, 2, 3, 4]);

    let (dropped, path) = begun("dropped");
    let refused = dropped.finish_in_steps(&mut || Err(EngineError::Cancelled));
    assert_eq!(refused, Err(EngineError::Cancelled));
    assert!(!path.exists());
    assert_eq!(folder.files(), 1);
}

/// Просьбы об опорном кадре слышит не всякий кодер: этот ставит их только по своему счёту. Кусок, который начался не с опорного, показал бы чужое, и его не кладут.
#[test]
fn a_film_that_leans_on_another_is_never_put_in_place() {
    let folder = Folder::new("leaning");
    let mut roll = roll(("ffv1", RARELY));
    let [first, second] = ["first", "second"].map(|name| folder.0.join(name));
    roll.begin(&first).unwrap();
    for frame in 0..4 {
        roll.add(&picture(frame)).unwrap();
    }
    roll.end().unwrap();
    shows(&first, &[0, 1, 2, 3]);
    roll.begin(&second).unwrap();
    // Иной кодер отдаёт кадры с опозданием, поэтому отказ слышен, самое позднее, в конце.
    let written = (4..8)
        .try_for_each(|frame| roll.add(&picture(frame)))
        .and_then(|()| roll.end());
    assert!(written.is_err());
    roll.abandon();
    assert_eq!(folder.files(), 1);
}
