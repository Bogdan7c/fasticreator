//! Картинку заменили под прежним именем, и силуэт у неё тот же, но стоит в другом месте. Столкновения у неё теперь другие, и посчитанное раньше к ней не относится.
#![allow(clippy::unwrap_used)]
use super::{
    kept_tests::{Desk, Folder},
    likeness::tests::shapes_of,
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
use physics::Profile;
use std::path::{Path, PathBuf};

/// Размер картинки. Силуэт с неё снимают уменьшенным ровно в 3,125 раза, и двадцать пять её точек — это восемь точек силуэта.
const SIZE: [u32; 2] = [750, 423];
/// Сторона непрозрачного квадрата на ней.
const SQUARE: u32 = 75;
/// Верхний край квадрата.
const TOP: u32 = 175;
/// Левый край квадрата до замены и после неё.
///
/// Всё по ширине кратно двадцати пяти: края попадают ровно между точками силуэта, и каждая из них либо занята целиком, либо пуста. Полутона видеокарты округляют по-своему, а здесь их нет, и квадрат
/// на любой карте обводится одинаково, где бы он ни стоял.
const PLACES: [u32; 2] = [125, 525];
/// Масштаб клипа. От замены квадрат уходит на пять своих ширин: одной полки под ним хватает, чтобы два падения разошлись.
const SCALE: f32 = 25.0;
/// Где стоит вторая картинка.
const SECOND: [f32; 2] = [600.0, -200.0];

/// Рисует картинку, на которой квадрат начинается от `left`.
fn draw(file: &Path, left: u32) {
    let ([width, height], top) = (SIZE, TOP);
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

/// Насколько середина квадрата с таким левым краем правее середины клипа, в точках кадра.
fn aside(stage: &Stage, left: u32) -> f32 {
    let frame = stage.project.settings().frame_size();
    let point = frame.height() as f32 / SIZE[1] as f32 * SCALE / 100.0;
    ((left + SQUARE / 2) as f32 - SIZE[0] as f32 / 2.0) * point
}

/// Две одинаковые картинки падают рядом. Полка стоит точно под прежним местом квадрата второй: её половина вдвое шире половины квадрата, а новое место от неё в полутора её ширинах.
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
        let [x, y] = SECOND;
        for (clip, place) in falling.into_iter().zip([-x, x]) {
            stage.restyle(clip, |style| {
                style.set_scale_axes(SCALE, SCALE);
                (style.pos_x, style.pos_y) = (place, y);
            });
        }
        let [_, second] = falling;
        let under_the_former = x + aside(&stage, PLACES[0]);
        stage.square(PhysicsRole::Obstacle, [under_the_former, 150.0]);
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
    let former = shapes_of(&kept.plan()).profiles;
    kept.keep();
    let (former_place, _) = kept.look(pair.second, 3.0);
    draw(&pair.file, PLACES[1]);
    let alone = Folder::new("replaced-alone");
    let fresh = Desk::open(&pair.stage.project, &alone);
    // Форма у обеих картинок обязана быть одной: иначе прежнее отвергли бы из-за неё, и о месте эта проверка не сказала бы ничего.
    let present = shapes_of(&fresh.plan()).profiles;
    let forms = |own: &[Profile]| -> Vec<Profile> {
        let nowhere = own.iter().map(|own| own.standing_at([0.0; 2]));
        nowhere.collect()
    };
    assert_eq!(forms(&former), forms(&present), "форма другая");
    // Как упадёт новая картинка, говорит расчёт, который о прежней ничего не знает.
    let (present_place, _) = fresh.look(pair.second, 3.0);
    let apart = (present_place.x - former_place.x).hypot(present_place.y - former_place.y);
    assert!(
        apart > 100.0,
        "{former_place:?} и {present_place:?}: сцена прежнее падение от нового не отличает"
    );
    let (shown, _) = Desk::open(&pair.stage.project, &beside).look(pair.second, 3.0);
    near(shown.x, present_place.x, 0.5);
    near(shown.y, present_place.y, 0.5);
}
