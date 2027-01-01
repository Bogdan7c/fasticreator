//! Длинные цепочки ([`chains`]): место последнего клипа зависит от всех остальных, и каждый из них обязан быть посчитан один раз.
use super::{dice::reopened, *};
use crate::{
    editor::FamilyEdit,
    model::{
        beside::{Beside, Side},
        knowledge::Knowledge,
        project::{answers_counted, clips_compared, standing::watch},
        ruler::frames_when_wrapped,
    },
    project_file::load_document,
    test_support::{
        TempDir,
        chains::{chain_file, clip_id, middles},
    },
};

const AT: f64 = 1.0;

fn opened(length: usize) -> Project {
    let folder = TempDir::new("long-chains");
    let path = folder.path().join("chain.fcreator");
    std::fs::write(&path, chain_file(length)).unwrap();
    let loaded = load_document(&path).unwrap();
    assert!(loaded.untied.is_empty(), "круга здесь нет");
    loaded.document
}

/// Сколько раз посчитали чужие клипы, чтобы поставить на место клип `clip`.
fn answers_for(document: &Project, clip: ClipId) -> usize {
    let sights = document.sights_of(clip, &Knowledge::default());
    answers_counted();
    document
        .clip(clip)
        .unwrap()
        .posed_look_at(seconds(AT), &sights);
    answers_counted()
}

/// Сколько раз на плашку цепочки позволено посчитать её место: вид, рамку и место в ряду, и каждое — с тем, чего не хватило с первого раза.
const ANSWERS_PER_PLATE: usize = 8;

/// Вдвое длиннее цепочка — вдвое больше работы, а не вчетверо и не в миллион раз.
#[test]
fn a_chain_of_two_hundred_grows_evenly() {
    let counts = [50, 100, 200].map(|length| {
        let document = opened(length);
        let count = answers_for(&document, clip_id(length - 1));
        assert!(count <= length * ANSWERS_PER_PLATE, "{length}: {count}");
        // Кого спросили впервые, остальные уже знают: вместе они дороже последней лишь на самих себя.
        let knowledge = Knowledge::default();
        let views = document.lookout(document.tracks(), &knowledge);
        for number in 0..length {
            let clip = document.clip(clip_id(number)).unwrap();
            clip.posed_look_at(seconds(AT), &views.sights_of(clip));
        }
        let all = answers_counted();
        assert!(all <= length * ANSWERS_PER_PLATE, "{length}: {all}");
        count
    });
    let [fifty, hundred, two_hundred] = counts;
    assert!(
        hundred <= fifty * 5 / 2 && two_hundred <= hundred * 5 / 2,
        "{counts:?}"
    );
}

/// Тысяча плашек открывается из файла, каждая стоит вплотную к предыдущей, и правка первой увозит всех.
#[test]
fn a_thousand_plates_open_stand_in_a_row_and_move_together() {
    const LENGTH: usize = 1_000;
    let document = opened(LENGTH);
    let places = middles(&document, LENGTH, seconds(AT));
    let step = places[1] - places[0];
    assert!(step > 0.0);
    let is_even = |places: &[f32]| {
        let gaps = places.windows(2).map(|pair| pair[1] - pair[0]);
        // Дальние плашки в сотнях тысяч точек от середины кадра, и числа там уже грубее.
        gaps.map(|gap| (gap - step).abs()).fold(0.0, f32::max) < 1.0
    };
    assert!(is_even(&places));
    let mut editor = Viewer::new(document);
    let mut style = editor.document().clip(clip_id(0)).unwrap().style().clone();
    style.pos_x += 300.0;
    let clip = clip_id(0);
    apply_ok(&mut editor, EditorCommand::SetClipStyle { clip, style });
    let moved = middles(editor.document(), LENGTH, seconds(AT));
    assert!(is_even(&moved));
    assert!((moved[LENGTH - 1] - places[LENGTH - 1] - 300.0).abs() < 1.0);
    assert!(reopened(editor.document()).unwrap() == *editor.document());
}

/// Стек, которого хватает на работу с одним клипом, но не с тысячей сразу.
const SMALL_STACK: usize = 64 << 10;

/// Взгляд на тысячу плашек сравнивают, печатают и отпускают, не кончив стека.
#[test]
fn a_look_at_a_thousand_plates_is_compared_printed_and_let_go() {
    const LENGTH: usize = 1_000;
    let document = opened(LENGTH);
    let look = || document.sights_of(clip_id(LENGTH - 1), &Knowledge::default());
    let (one, other) = (look(), look());
    assert!(one == other);
    let told = format!("{one:?}");
    assert_eq!(told, format!("{other:?}"));
    let words = essence::text_of(&one);
    assert_eq!(words, essence::text_of(&other));
    let mut style = document.clip(clip_id(0)).unwrap().style().clone();
    style.pos_x += 1.0;
    let mut editor = Viewer::new(document);
    let clip = clip_id(0);
    apply_ok(&mut editor, EditorCommand::SetClipStyle { clip, style });
    let moved = editor
        .document()
        .sights_of(clip_id(LENGTH - 1), &Knowledge::default());
    assert!(
        one != moved,
        "первая плашка уехала, и взгляд последней уже другой"
    );
    assert!(
        words != essence::text_of(&moved),
        "и отпечаток падения тоже"
    );
    assert!(told != format!("{moved:?}"), "и отпечаток картинки тоже");
    // Вызовом в вызове тысяча плашек сюда бы не поместилась.
    let small = std::thread::Builder::new().stack_size(SMALL_STACK);
    let compared = small.spawn(move || {
        let is_same = one == other;
        drop((one, other, moved));
        is_same
    });
    assert!(compared.unwrap().join().unwrap());
}

/// План монтажа сверяют с прежним клип за клипом. Цепочка у них одна, и каждую плашку сверяют один раз, нашлась разница или нет.
#[test]
fn a_chain_is_compared_plate_by_plate() {
    const LENGTH: usize = 200;
    let document = opened(LENGTH);
    let knowledge = Knowledge::default();
    let looks = |document: &Project| -> Vec<_> {
        let views = document.lookout(document.tracks(), &knowledge);
        let clips = (0..LENGTH).map(|number| document.clip(clip_id(number)).unwrap());
        clips.map(|clip| views.sights_of(clip)).collect()
    };
    let (one, same) = (looks(&document), looks(&document));
    clips_compared();
    assert!(one == same);
    let compared = clips_compared();
    // Плашку видят соседкой и родителем, и спрашивают у неё при этом разное.
    assert!(compared <= LENGTH * 2, "{compared}");
    let mut style = document.clip(clip_id(0)).unwrap().style().clone();
    style.pos_x += 10.0;
    let mut editor = Viewer::new(document);
    let clip = clip_id(0);
    apply_ok(&mut editor, EditorCommand::SetClipStyle { clip, style });
    let moved = looks(editor.document());
    let is_same: Vec<bool> = one
        .iter()
        .zip(&moved)
        .map(|(one, moved)| one == moved)
        .collect();
    // Первая сама ни за кого не держится, а остальные все на ней.
    assert!(is_same[0] && is_same[1..].iter().all(|is_same| !is_same));
    let compared = clips_compared();
    assert!(compared <= LENGTH * 2, "{compared}");
}

/// Пока документ прежний, показ собирает взгляд один раз, а правку видит сразу.
#[test]
fn a_look_for_the_show_is_kept_until_the_document_changes() {
    const LENGTH: usize = 50;
    let document = opened(LENGTH);
    let knowledge = Knowledge::default();
    let last = clip_id(LENGTH - 1);
    let place = |document: &Project| {
        let sights = document.sights_of(last, &knowledge);
        let clip = document.clip(last).unwrap();
        clip.posed_look_at(seconds(AT), &sights).middle.x
    };
    let before = place(&document);
    answers_counted();
    assert!((place(&document) - before).abs() < f32::EPSILON);
    assert_eq!(answers_counted(), 0, "чужие клипы уже посчитаны");
    let mut style = document.clip(clip_id(0)).unwrap().style().clone();
    style.pos_x += 300.0;
    let mut editor = Viewer::new(document.clone());
    let clip = clip_id(0);
    apply_ok(&mut editor, EditorCommand::SetClipStyle { clip, style });
    assert!((place(editor.document()) - before - 300.0).abs() < 1.0);
    assert!(
        (place(&document) - before).abs() < f32::EPSILON,
        "прежний документ прежний"
    );
}

/// Круг на дне длинной цепочки: плашка стоит рядом с титром, который сама же и облегает. Цепочка от этого не дороже, и все видят эту пару в одном месте.
#[test]
fn a_circle_below_a_long_chain_costs_nothing_and_looks_the_same_to_all() {
    const LENGTH: usize = 60;
    let mut editor = Viewer::new(opened(LENGTH));
    let knowledge = Knowledge::default();
    let (plate, at) = (clip_id(0), seconds(AT));
    let spec = ClipSpec::text("Name", "Name", range(0.0, 4.0));
    let title = super::music::inserted(&apply_ok(&mut editor, EditorCommand::ConnectClip { spec }));
    let stand = FamilyEdit::StandBeside {
        clip: plate,
        beside: Some(Beside {
            pieces: vec![title],
            side: Side::Below,
            gap: 10.0,
        }),
        at,
    };
    apply_ok(&mut editor, EditorCommand::Family(stand));
    let titles = vec![title];
    let frames = frames_when_wrapped(editor.document(), plate, &titles, at, &knowledge).unwrap();
    let wrap = FamilyEdit::Wrap {
        plate,
        titles,
        frames,
        at,
    };
    apply_ok(&mut editor, EditorCommand::Family(wrap));
    let document = editor.document();
    assert!(
        document
            .circle_around(document.clip(plate).unwrap())
            .is_some()
    );
    let last = document.clip(clip_id(LENGTH - 1)).unwrap();
    assert!(
        document.circle_around(last).is_none(),
        "сама цепочка не в круге"
    );
    let count = answers_for(document, last.id());
    assert!(count <= LENGTH * ANSWERS_PER_PLATE, "{count}");
    watch::taken();
    for clip in document.tracks().iter().flat_map(|track| track.clips()) {
        let wrong = document.disagreements_of(clip, at);
        assert!(wrong.is_empty(), "{wrong:?}");
    }
    assert!(watch::taken().is_empty());
}
