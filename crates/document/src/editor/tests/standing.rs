//! Кто чьё место спрашивает. Клипы держатся друг за друга дюжиной способов, и вместе эти связи замыкают круг, которого ни одна из них не
//! обещала. Что бы ни вышло, каждый кадр считается, а файл открывается.
use super::{
    circles::leads,
    dice::{Dice, reopened},
    *,
};
use crate::{
    editor::{CopiesEdit, FamilyEdit, PhysicsEdit},
    model::{
        beside::{Beside, Side},
        ids::ObjectId,
        keyframe::KeyframeParameter,
        knowledge::Knowledge,
        mask::MaskVector,
        matte::{Matte, MatteReading},
        physics::{LinkKind, Physics, PhysicsRole},
        project::{Clip, Follower, GapPolicy, LinkPolicy, TrackingEdit, standing::watch},
        ruler::{drawn_points, frames_when_wrapped},
        shape::{LineEnd, Shape, ShapeKind},
        tracking::scene::Scene,
    },
    project_file::{encode, load_document},
    test_support::TempDir,
};
use std::collections::BTreeSet;

/// Моменты, в которые смотрят на клипы: одни уже кончились, другие ещё не начались.
const LOOKS: [f64; 3] = [0.5, 2.5, 5.0];

/// Все, кто умеет держаться за других: плашка, овал, стрелка, верёвка, титр и съёмка с предметом.
pub(super) struct Cast {
    pub editor: Viewer,
    pub clips: Vec<ClipId>,
    object: ObjectId,
}

impl Cast {
    pub fn new() -> Self {
        let scene = Scene::new();
        let object = scene.object;
        let mut editor = Viewer::new(scene.project);
        let shapes = [
            (Shape::new(ShapeKind::Rectangle), range(0.0, 4.0)),
            (Shape::new(ShapeKind::Ellipse), range(1.0, 6.0)),
            (Shape::new(ShapeKind::Arrow), range(0.0, 6.0)),
        ];
        let rope = Physics::new(PhysicsRole::Link(LinkKind::Rope));
        let rope = ClipSpec::shape(Shape::new(ShapeKind::Line), range(0.0, 6.0)).with_physics(rope);
        let shapes = shapes.map(|(shape, range)| ClipSpec::shape(shape, range));
        let mut clips = vec![scene.clip, scene.title];
        for (number, spec) in shapes.into_iter().chain([rope]).enumerate() {
            let change = apply_ok(&mut editor, EditorCommand::ConnectClip { spec });
            let clip = super::music::inserted(&change);
            let mut style = editor.document().clip(clip).unwrap().style().clone();
            style.pos_x = 150.0 * number as f32 - 300.0;
            style.pos_y = 90.0 * number as f32 - 120.0;
            apply_ok(&mut editor, EditorCommand::SetClipStyle { clip, style });
            clips.push(clip);
        }
        Self {
            editor,
            clips,
            object,
        }
    }
}

/// Чем клип держится за другой. `None` — такому клипу держаться так нечем.
type Tie = fn(&Cast, ClipId, ClipId) -> Option<EditorCommand>;

fn held_end(cast: &Cast, clip: ClipId, other: ClipId, end: LineEnd) -> Option<EditorCommand> {
    let document = cast.editor.document();
    document.clip(other)?.media_source()?;
    let follower = Follower::LineEnd { clip, end };
    let at = seconds(1.5);
    let follow = document.follow_from_here(follower, cast.object, at, &Knowledge::default());
    Some(EditorCommand::EditTracking(TrackingEdit::HoldEnd {
        clip,
        end,
        follow: Some(follow?),
        seen_at: at,
    }))
}

const fn gripped(clip: ClipId, other: ClipId, end: LineEnd) -> EditorCommand {
    EditorCommand::EditPhysics {
        clip,
        edit: PhysicsEdit::Grip {
            end,
            held: Some((other, MaskVector::new(10.0, -20.0))),
            seen_at: Time::ZERO,
        },
    }
}

const fn beside(clip: ClipId, pieces: Vec<ClipId>, side: Side) -> EditorCommand {
    EditorCommand::Family(FamilyEdit::StandBeside {
        clip,
        beside: Some(Beside {
            pieces,
            side,
            gap: 24.0,
        }),
        at: Time::ZERO,
    })
}

/// Всё, чем один клип бывает привязан к другому. Место спрашивают не все: остальные здесь, чтобы это и проверить.
const TIES: [(&str, Tie); 13] = [
    ("родитель", |_, clip, other| {
        Some(EditorCommand::Family(FamilyEdit::SetParent {
            clip,
            parent: Some(other),
            at: seconds(1.5),
        }))
    }),
    ("сосед", |_, clip, other| {
        Some(beside(clip, vec![other], Side::Below))
    }),
    ("плашка", |cast, plate, title| {
        let document = cast.editor.document();
        let (at, titles) = (seconds(1.5), vec![title]);
        let frames = frames_when_wrapped(document, plate, &titles, at, &Knowledge::default());
        Some(EditorCommand::Family(FamilyEdit::Wrap {
            plate,
            titles,
            frames: frames?,
            at,
        }))
    }),
    ("группа", |_, clip, other| {
        Some(EditorCommand::Family(FamilyEdit::Group {
            clips: vec![clip, other],
            middle: MaskVector::ZERO,
            at: Time::ZERO,
        }))
    }),
    ("за предметом", |cast, clip, other| {
        let document = cast.editor.document();
        document.clip(other)?.media_source()?;
        let at = seconds(1.5);
        let follower = Follower::Clip(clip);
        let follow = document.follow_from_here(follower, cast.object, at, &Knowledge::default());
        Some(EditorCommand::EditTracking(TrackingEdit::Follow {
            clip,
            follow: Some(follow?),
            seen_at: at,
        }))
    }),
    ("начало линии", |cast, clip, other| {
        held_end(cast, clip, other, LineEnd::Start)
    }),
    ("конец линии", |cast, clip, other| {
        held_end(cast, clip, other, LineEnd::Finish)
    }),
    ("начало верёвки", |_, clip, other| {
        Some(gripped(clip, other, LineEnd::Start))
    }),
    ("конец верёвки", |_, clip, other| {
        Some(gripped(clip, other, LineEnd::Finish))
    }),
    ("место от места", |cast, clip, other| {
        leads(KeyframeParameter::Position)(cast.editor.document(), clip, other)
    }),
    ("маска", |_, clip, other| {
        Some(EditorCommand::Family(FamilyEdit::SetMatte {
            clip,
            matte: Some(Matte::new(other, MatteReading::Shape)),
        }))
    }),
    ("путь копий", |_, clip, other| {
        Some(EditorCommand::EditCopies {
            clip,
            edit: CopiesEdit::Guide(other),
        })
    }),
    (
        "тело не задевает тело",
        |_, clip, other| {
            Some(EditorCommand::EditPhysics {
                clip,
                edit: PhysicsEdit::ToggleName(other),
            })
        },
    ),
];

/// Считает место и рисунок каждого клипа. Место есть всегда, оно конечно, и, пока круга нет, все видят клип в одном и том же месте.
fn look_around(document: &Project, told: &str) {
    watch::taken();
    let knowledge = Knowledge::default();
    for clip in document.tracks().iter().flat_map(|track| track.clips()) {
        // В меню стоят ровно те, кому клип и правда можно отдать: считают их разом, а правка проверяет одного.
        let offered = document.parents_for(clip.id());
        let clips = document.tracks().iter().flat_map(|track| track.clips());
        for other in
            clips.filter(|other| other.media_source().is_none() && clip.media_source().is_none())
        {
            let is_together = other.start() < clip.end() && clip.start() < other.end();
            let is_offered = offered.iter().any(|offered| offered.id() == other.id());
            let can = is_together && document.can_belong(clip.id(), other.id());
            assert_eq!(
                is_offered,
                can,
                "{told}: {} и {}",
                clip.name(),
                other.name()
            );
        }
        let sights = document.sights_of(clip.id(), &knowledge);
        for at in LOOKS.map(seconds) {
            let shown = clip.shown_style_at(at, &sights);
            let posed = clip.posed_look_at(at, &sights);
            let places = [shown.pos_x, shown.pos_y, posed.middle.x, posed.middle.y];
            assert!(
                places.iter().all(|place| place.is_finite()),
                "{told}: {} стоит в {places:?}",
                clip.name()
            );
            let drawn = drawn_points(document, clip, at, &knowledge);
            assert!(drawn.iter().all(|point| point.is_finite()), "{told}");
            let wrong = document.disagreements_of(clip, at);
            assert!(wrong.is_empty(), "{told}, в {at:?}: {wrong:?}");
        }
    }
    let stopped = watch::taken();
    assert!(
        stopped.is_empty(),
        "{told}: круг нашли не заранее, а на пороге: {stopped:?}"
    );
}

/// Каждая связь против каждой, на каждой паре клипов: туда и обратно и дважды в одну сторону.
#[test]
fn every_two_ties_leave_every_clip_a_place() {
    let cast = Cast::new();
    let base = cast.editor.confirmed_document().clone();
    let mut circles = BTreeSet::new();
    let mut tried = 0;
    for (name, tie) in TIES {
        for (one, other) in pairs(&cast.clips) {
            let Some(first) = tie(&cast, one, other) else {
                continue;
            };
            let mut tied = Cast {
                editor: Viewer::new(base.clone()),
                clips: cast.clips.clone(),
                object: cast.object,
            };
            if tied.editor.apply(first).is_err() {
                continue;
            }
            let once = tied.editor.confirmed_document().clone();
            for (back, tie_back) in TIES {
                for (from, to) in [(other, one), (one, other)] {
                    tied.editor = Viewer::new(once.clone());
                    let Some(second) = tie_back(&tied, from, to) else {
                        continue;
                    };
                    if tied.editor.apply(second).is_err() {
                        continue;
                    }
                    let way = if from == other {
                        "обратно"
                    } else {
                        "туда же"
                    };
                    let names = [one, other].map(|id| base.clip(id).unwrap().name().to_owned());
                    let told = format!("{name} и {back} {way}: {names:?}");
                    look_around(tied.editor.document(), &told);
                    let document = tied.editor.document();
                    let circled = document.tracks().iter().flat_map(|track| track.clips());
                    let circled = circled.filter_map(|clip| document.circle_around(clip));
                    if circled.count() > 0 {
                        circles.insert((name, back));
                    }
                    tried += 1;
                }
            }
        }
    }
    assert!(tried > 1_000, "{tried}");
    let known: BTreeSet<_> = CIRCLES.into_iter().collect();
    assert_eq!(circles, known);
}

/// Связи, которые вдвоём замыкают настоящий круг, хотя каждую из них редактор даёт. Остальные пары либо не мешают друг другу, либо вторую не дают.
const CIRCLES: [(&str, &str); 7] = [
    ("за предметом", "родитель"),
    ("конец верёвки", "сосед"),
    ("начало верёвки", "сосед"),
    ("родитель", "за предметом"),
    ("сосед", "конец верёвки"),
    ("сосед", "начало верёвки"),
    ("сосед", "плашка"),
];

/// В файле бывает что угодно, и круг, которого редактор не дал бы, тоже. Такой файл открывается, каждый клип на месте, а о связи, которую пришлось
/// снять, сказано.
#[test]
fn a_file_with_a_circle_opens_and_says_what_it_let_go() {
    let cast = Cast::new();
    let base = cast.editor.confirmed_document().clone();
    let tied = |tie: Tie, one: ClipId, other: ClipId| {
        let command = tie(&cast, one, other)?;
        let mut editor = Viewer::new(base.clone());
        editor.apply(command).ok()?;
        Some(editor.confirmed_document().clone())
    };
    let mut let_go = BTreeSet::new();
    for (name, tie) in TIES {
        for (back, tie_back) in TIES {
            for (one, other) in pairs(&cast.clips) {
                let Some(there) = tied(tie, one, other) else {
                    continue;
                };
                let Some(home) = tied(tie_back, other, one) else {
                    continue;
                };
                // Второй клип берут из другого файла вместе с его связью: так круг и появляется.
                let bytes = with_the_clip_of(&there, &home, other);
                let told = format!("файл: {name} и {back}");
                let loaded = opened_file(&bytes, &told);
                look_around(&loaded.0, &told);
                // Открытое в порядке: дальше оно ходит через файл без потерь.
                let opened = Viewer::new(loaded.0).confirmed_document().clone();
                look_around(&opened, &told);
                assert!(reopened(&opened).unwrap() == opened, "{told}");
                if !loaded.1.is_empty() {
                    let_go.insert((name, back));
                }
            }
        }
    }
    for both_ways in ["родитель", "сосед", "маска"] {
        assert!(
            let_go.contains(&(both_ways, both_ways)),
            "{both_ways}: {let_go:?}"
        );
    }
    assert!(let_go.contains(&("сосед", "плашка")) || let_go.contains(&("плашка", "сосед")));
    assert!(
        !let_go.contains(&("путь копий", "путь копий")),
        "это не круг"
    );
}

/// Файл документа `there`, где клип `clip` записан таким, каким он лежит в `home`.
fn with_the_clip_of(there: &Project, home: &Project, clip: ClipId) -> Vec<u8> {
    let [mut file, other] = [there, home].map(|document| {
        let bytes = encode(document).unwrap();
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
    });
    let is_it = |record: &serde_json::Value| record["id"] == clip.value();
    let tracks = other["project"]["tracks"].as_array().unwrap().iter();
    let mut clips = tracks.flat_map(|track| track["clips"].as_array().unwrap());
    let record = clips.find(|record| is_it(record)).unwrap().clone();
    let tracks = file["project"]["tracks"].as_array_mut().unwrap();
    let clips = tracks
        .iter_mut()
        .flat_map(|track| track["clips"].as_array_mut().unwrap());
    *clips.into_iter().find(|record| is_it(record)).unwrap() = record;
    serde_json::to_vec(&file).unwrap()
}

/// Документ из файла и клипы, которые при открытии отпустили.
fn opened_file(bytes: &[u8], told: &str) -> (Project, Vec<ClipId>) {
    let folder = TempDir::new("standing-circles");
    let path = folder.path().join("circle.fcreator");
    std::fs::write(&path, bytes).unwrap();
    let loaded = load_document(&path).unwrap_or_else(|error| panic!("{told}: {error:?}"));
    (loaded.document, loaded.untied)
}

/// Ряд из тридцати плашек, каждая со своим именем. Место последней зависит от всех остальных, но каждую спрашивают считанные разы: иначе длинный ряд
/// вешал бы окно.
#[test]
fn a_long_row_asks_each_plate_a_few_times() {
    /// Сколько раз на плашку ряда позволено заглянуть в чужой клип.
    const LOOKS_PER_PLATE: usize = 4;
    const PLATES: usize = 30;
    let mut editor = Viewer::new(Project::new(ProjectSettings::default()));
    let knowledge = Knowledge::default();
    let plates: Vec<ClipId> = (0..PLATES)
        .map(|number| {
            let specs = [
                ClipSpec::text("Name", &format!("Name {number}"), range(0.0, 4.0)),
                ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range(0.0, 4.0)),
            ];
            let [title, plate] = specs.map(|spec| {
                let change = apply_ok(&mut editor, EditorCommand::ConnectClip { spec });
                super::music::inserted(&change)
            });
            let titles = vec![title];
            let document = editor.document();
            let frames = frames_when_wrapped(document, plate, &titles, Time::ZERO, &knowledge);
            let wrap = FamilyEdit::Wrap {
                plate,
                titles,
                frames: frames.unwrap(),
                at: Time::ZERO,
            };
            apply_ok(&mut editor, EditorCommand::Family(wrap));
            plate
        })
        .collect();
    for pair in plates.windows(2) {
        apply_ok(&mut editor, beside(pair[1], vec![pair[0]], Side::RightOf));
    }
    let document = editor.document();
    for clip in document.tracks().iter().flat_map(|track| track.clips()) {
        let looks = document.looks_around_from(clip);
        assert!(
            looks <= PLATES * LOOKS_PER_PLATE,
            "{}: {looks}",
            clip.name()
        );
        assert!(document.disagreements_of(clip, seconds(1.0)).is_empty());
    }
}

fn pairs(clips: &[ClipId]) -> impl Iterator<Item = (ClipId, ClipId)> + '_ {
    let all = clips
        .iter()
        .flat_map(|one| clips.iter().map(|other| (*one, *other)));
    all.filter(|(one, other)| one != other)
}

/// Сколько случайных историй проживают и сколько в каждой правок.
const LIVES: u64 = 40;
const EDITS: usize = 40;

/// Произвольные связи между шестью клипами вперемешку с обычными правками.
#[test]
fn any_ties_in_any_order_leave_every_clip_a_place() {
    let (mut slowest, mut whose) = (std::time::Duration::ZERO, String::new());
    for life in super::dice::asked_runs().unwrap_or(0..LIVES) {
        let mut cast = Cast::new();
        let mut dice = Dice::new(life);
        let mut history = Vec::new();
        for _ in 0..EDITS {
            let clips: Vec<ClipId> = {
                let tracks = cast.editor.document().tracks().iter();
                tracks
                    .flat_map(|track| track.clips())
                    .map(Clip::id)
                    .collect()
            };
            if clips.is_empty() {
                break;
            }
            let Some((name, command)) = random_edit(&cast, &mut dice, &clips) else {
                continue;
            };
            if name == "отмена" {
                let _ = cast.editor.undo();
            } else if cast.editor.apply(command).is_err() {
                continue;
            }
            history.push(name);
            let started = std::time::Instant::now();
            let told = format!("история {life}: {history:?}");
            look_around(cast.editor.document(), &told);
            if started.elapsed() > slowest {
                (slowest, whose) = (started.elapsed(), told);
            }
        }
        let known = cast.editor.confirmed_document();
        let opened = reopened(known).unwrap();
        assert!(opened == *known, "история {life}: файл другой: {history:?}");
    }
    println!("дольше всего {slowest:?}: {whose}");
}

fn random_edit(
    cast: &Cast,
    dice: &mut Dice,
    clips: &[ClipId],
) -> Option<(&'static str, EditorCommand)> {
    /// Сколько правок из десяти связывают.
    const TYING: usize = 7;
    let (clip, other) = (dice.pick(clips)?, dice.pick(clips)?);
    if dice.roll(10) < TYING {
        let (name, tie) = dice.pick(&TIES)?;
        return Some((name, tie(cast, clip, other)?));
    }
    let own = cast.editor.document().clip(clip)?;
    Some(match dice.roll(5) {
        0 => {
            let mut style = own.style().clone();
            style.pos_x += dice.roll(300) as f32 - 150.0;
            style.rotation = dice.roll(360) as f32;
            ("сдвиг", EditorCommand::SetClipStyle { clip, style })
        }
        1 => (
            "разрез",
            EditorCommand::SplitClips {
                clips: vec![clip],
                at: dice.moment(6.0),
                links: LinkPolicy::IgnoreLinks,
            },
        ),
        2 => (
            "переезд",
            EditorCommand::MoveClip {
                clip,
                to_track: {
                    let mut tracks = cast.editor.document().tracks().iter();
                    tracks.find(|track| track.clip(clip).is_some())?.id()
                },
                start: dice.moment(8.0),
            },
        ),
        3 if clips.len() > 4 => (
            "удаление",
            EditorCommand::DeleteClips {
                clips: vec![clip],
                gap: GapPolicy::Keep,
                links: LinkPolicy::IgnoreLinks,
            },
        ),
        _ => (
            "отмена",
            EditorCommand::SplitClips {
                clips: Vec::new(),
                at: Time::ZERO,
                links: LinkPolicy::IgnoreLinks,
            },
        ),
    })
}
