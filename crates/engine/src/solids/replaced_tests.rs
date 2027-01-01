//! Картинку заменили под прежним именем, и силуэт у неё тот же, но стоит в другом месте. Столкновения у неё теперь другие, и посчитанное раньше к ней не относится.
#![allow(clippy::unwrap_used)]
use super::{
    kept_tests::{Desk, Folder},
    tests::{Stage, near, range, seconds},
};
use crate::{
    model::{
        ids::ClipId,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        physics::{Physics, PhysicsRole},
        project::{ClipSpec, MediaPlace, NewTrackPlace, Speed},
        time::Time,
    },
    test_support::{DirectEdits as _, TempDir},
};
use media_engine::test_support::media;
use std::path::{Path, PathBuf};

/// Размер картинки. Силуэт снимают уменьшенным: одна его точка — ровно 3,125 точки такой картинки по ширине. Сдвиг на 200 точек ложится на эту сетку без остатка, и на уменьшенные копии, из которых
/// видеокарта берёт цвет, тоже: силуэт повторяется, где бы квадрат ни стоял.
const SIZE: [u32; 2] = [400, 423];
/// Сторона непрозрачного квадрата на ней.
const SQUARE: u32 = 84;
/// Слева и справа от середины картинки.
const PLACES: [u32; 2] = [50, 250];

/// Рисует картинку, на которой квадрат начинается от `left`.
fn draw(file: &Path, left: u32) {
    let ([width, height], top) = (SIZE, 170);
    let (right, bottom) = (left + SQUARE, top + SQUARE);
    let alpha = format!("255*gte(X,{left})*lt(X,{right})*gte(Y,{top})*lt(Y,{bottom})");
    let picture = media(
        &format!("replaced-{left}.png"),
        &format!(
            "-f lavfi -i color=white:s={width}x{height},format=rgba,geq=r=200:g=40:b=40:a='{alpha}' -frames:v 1"
        ),
    );
    std::fs::copy(picture, file).unwrap();
}

/// Две одинаковые картинки падают рядом. Под левой половиной второй стоит полка.
struct Pair {
    stage: Stage,
    second: ClipId,
    /// Файл второй картинки.
    file: PathBuf,
}

impl Pair {
    fn new(folder: &TempDir) -> Self {
        let mut stage = Stage::new();
        let files = ["first.png", "second.png"].map(|name| folder.file(name));
        let falling = files.each_ref().map(|file| {
            draw(file, PLACES[0]);
            let streams = MediaStreams::only(MediaKind::Video);
            let source = MediaSourceSpec::new("square", streams, seconds(60.0));
            let source = source.with_path(file.to_str().unwrap()).into_still_image();
            let source = stage.project.add_source(source).unwrap();
            let time = range(0.0, 4.0);
            let clip = ClipSpec::media("Square", source, time, Time::ZERO, Speed::NORMAL);
            let clip = clip.with_physics(Physics::new(PhysicsRole::Solid));
            let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
            stage.project.insert_media(clip, place).unwrap().main.clip
        });
        for (clip, place) in falling.into_iter().zip([-600.0, 600.0]) {
            stage.restyle(clip, |style| {
                style.set_scale_axes(50.0, 50.0);
                (style.pos_x, style.pos_y) = (place, -200.0);
            });
        }
        let [_, second] = falling;
        stage.square(PhysicsRole::Obstacle, [500.0, 150.0]);
        let [_, file] = files;
        Self {
            stage,
            second,
            file,
        }
    }
}

/// Экспорт берёт монтаж, каким его заказали, и о новой картинке в нём ни слова: её видно только по самому файлу. Прежнее падение к ней не относится, хотя силуэт у неё тот же самый.
#[test]
fn the_same_square_in_another_place_falls_its_own_way() {
    let folder = TempDir::new("replaced-picture");
    let pair = Pair::new(&folder);
    let beside = Folder::new("replaced-picture");
    let kept = Desk::open(&pair.stage.project, &beside);
    kept.keep();
    let held = kept.look(pair.second, 3.0);
    draw(&pair.file, PLACES[1]);
    let fresh = Desk::open(&pair.stage.project, &Folder::new("replaced-alone"));
    let falls = fresh.look(pair.second, 3.0);
    assert!(
        falls.0.y > held.0.y + 100.0,
        "{held:?} и {falls:?}: новый квадрат обязан пройти мимо полки"
    );
    let shown = Desk::open(&pair.stage.project, &beside).look(pair.second, 3.0);
    near(shown.0.x, falls.0.x, 0.5);
    near(shown.0.y, falls.0.y, 0.5);
}
