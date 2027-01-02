//! Клип бросили на картинку: место ему находит одна работа, путь цели ищет вторая, а отменяется всё вместе.
mod chain;

use super::{
    early::{Customer, until},
    objects::{Street, named, puts_film, told},
    *,
};
use crate::test_support::TempDir;
use crate::{
    model::{
        effects::BuiltInEffect,
        ids::{ClipId, EffectId},
        knowledge::Knowledge,
        mask::MaskShape,
        media::{FileContent, MadeFrom, MediaKind, MediaStreams},
        project::{ClipEdge, ClipSpec, LinkPolicy, Place, Speed},
        settings::FrameSize,
        time::{TICKS_PER_SECOND, TimeRange},
    },
    session::services::objects::{
        aim::{attach::ATTACH, fake::FakeSight},
        masks::cut_out::CUT_OUT,
        search::SEARCH,
    },
};
use document::file_stamp::ContentMark;
use projection::Quad;

/// Лицо правее и выше середины: угол и размер в долях сторон картинки.
const FACE: ([f32; 2], [f32; 2]) = ([0.6, 0.5], [0.1, 0.2]);
/// Точка на нём, в пикселях проекта 1920×1080 от середины кадра.
const ON_FACE: [f32; 2] = [0.15 * 1920.0, 0.1 * 1080.0];
/// Точка, где лица нет, а предмет есть.
const ON_THING: [f32; 2] = [-200.0, 60.0];

/// Кадр, на котором видны одно лицо и один предмет.
fn sight() -> FakeSight {
    let sight = FakeSight::default();
    sight.faces.will_find(&[FACE]);
    sight.things.will_find(&[0.3], 0);
    sight
}

fn seconds(count: i64) -> Time {
    Time::from_ticks(count * TICKS_PER_SECOND)
}

impl Street {
    /// Просьба о титре, который отпустили в этой точке.
    fn attaching(&self, [x, y]: [f32; 2]) -> Value {
        json!({ "clip": named(self.title), "at": "1s", "point": { "x": x, "y": y } })
    }

    /// Бросает новый титр: появился он этой правкой, и к ней потом допишут остальное. Вместе с ним — просьба о нём.
    fn drops(&self, at: [f32; 2]) -> (ClipId, Value) {
        let whole = TimeRange::new(Time::ZERO, seconds(8)).unwrap();
        let spec = ClipSpec::text("dropped", "Привет", whole);
        let session = self.bench.host.session();
        let command = EditorCommand::ConnectClip { spec };
        let done = session.apply(self.bench.owner, Place::MAIN, command);
        let document = self.bench.document();
        let mut clips = document.clips_everywhere();
        let clip = clips.find(|clip| clip.name() == "dropped").unwrap().id();
        let mut input = self.attaching(at);
        input["clip"] = json!(named(clip));
        input["completes"] = json!(PriorEdit::of(&done.unwrap()).unwrap());
        (clip, input)
    }

    fn attaches(&self, input: Value) -> Value {
        let job = self.bench.orders(self.bench.owner, ATTACH, input);
        told(self.bench.ended(job))
    }

    fn place_of(&self, clip: ClipId) -> [f32; 2] {
        let document = self.bench.document();
        let style = document.clip(clip).unwrap().style();
        [style.pos_x, style.pos_y]
    }

    /// Кладёт эффект на ролик.
    fn puts_effect(&self) -> EffectId {
        self.bench.person(EditorCommand::AddClipEffect {
            clip: self.clip,
            kind: BuiltInEffect::GaussianBlur.into(),
            placement: crate::model::creative::EffectPlacement::Last,
        });
        let document = self.bench.document();
        let effects = document.clip(self.clip).unwrap().effects().instances();
        effects.last().unwrap().id()
    }

    fn masks_of_effect(&self) -> Vec<MaskShape> {
        let document = self.bench.document();
        let effects = document.clip(self.clip).unwrap().effects().instances();
        let masks = effects.last().unwrap().masks().masks().iter();
        masks.map(|mask| mask.shape()).collect()
    }

    fn splits(&self, clip: ClipId, at: Time) {
        self.bench.person(EditorCommand::SplitClips {
            clips: vec![clip],
            at,
            links: LinkPolicy::IgnoreLinks,
        });
    }

    /// Ролик лежит на диске, в файле видео под этим номером, и проект об этом знает. Ответ — примета содержимого.
    fn holds_film(&self, folder: &TempDir, number: u8) -> ContentMark {
        self.holds_film_in(&folder.file(&format!("street-{number}.mp4")), number)
    }

    fn holds_film_in(&self, file: &std::path::Path, number: u8) -> ContentMark {
        puts_film(file, number);
        let mark = ContentMark::at(file).unwrap();
        let document = self.bench.document();
        let source = document.media_source(self.video).unwrap();
        if source.asset_path() != file.to_str() {
            self.bench.person(EditorCommand::RelinkMediaSource {
                media: self.video,
                path: file.to_str().unwrap().to_owned(),
            });
        }
        self.renews(mark);
        mark
    }

    /// Проект узнал, что теперь в файле.
    fn renews(&self, mark: ContentMark) {
        let document = self.bench.document();
        let length = document.media_source(self.video).unwrap().duration();
        let found = FileContent::new(MediaStreams::only(MediaKind::Video), length).unwrap();
        let found = found.with_frame_size(FrameSize::new(1920, 1080).unwrap());
        self.bench.person(EditorCommand::RenewMediaSource {
            media: self.video,
            found: Some(found.unwrap().with_mark(Some(mark))),
        });
    }

    /// Просьба о титре, брошенном на лицо, которое заказчик уже увидел: на первой секунде ролика с этой приметой.
    fn drops_on_seen_face(&self, content: ContentMark) -> (ClipId, Value) {
        let (title, mut input) = self.drops(ON_FACE);
        let (corner, size) = FACE;
        let [left, top] = [corner[0] - 0.5, (corner[1] - 0.5) * 9.0 / 16.0];
        let [right, bottom] = [left + size[0], top + size[1] * 9.0 / 16.0];
        input["seen"] = json!({
            "subject": "face",
            "media": format!("media:{}", self.video.value()),
            "moment": "1s",
            "content": content.to_string(),
            "corners": [
                { "x": left, "y": top }, { "x": right, "y": top },
                { "x": right, "y": bottom }, { "x": left, "y": bottom },
            ],
        });
        (title, input)
    }

    /// Кладёт поверх ролика другой.
    fn covers(&self) {
        let other = self.first_file().with_file_name("other.mp4");
        puts_film(&other, 9);
        let media = self.adds_video(&other);
        let whole = TimeRange::new(Time::ZERO, seconds(8)).unwrap();
        let spec = ClipSpec::media("other", media, whole, Time::ZERO, Speed::NORMAL);
        self.bench.person(EditorCommand::ConnectClip { spec });
    }

    /// Сдвигает ролик: в тот же миг монтажа виден другой его кадр.
    fn slips(&self) {
        let document = self.bench.document();
        self.bench.person(EditorCommand::MoveClip {
            clip: self.clip,
            to_track: document.track_of_clip(self.clip).unwrap().id(),
            start: Time::from_ticks(TICKS_PER_SECOND / 2),
        });
    }

    /// Правит рядом то, от чего картинка под точкой прежняя.
    fn dims(&self) {
        let document = self.bench.document();
        let mut style = document.clip(self.clip).unwrap().style().clone();
        style.opacity = 50.0;
        let clip = self.clip;
        self.bench
            .person(EditorCommand::SetClipStyle { clip, style });
    }

    fn trims(&self, clip: ClipId, at: Time) {
        let edge = ClipEdge::End;
        self.bench
            .person(EditorCommand::TrimClip { clip, edge, at });
    }
}

/// Лицо на другой картинке: в другом месте, но под той же точкой.
const MOVED_FACE: ([f32; 2], [f32; 2]) = ([0.55, 0.3], [0.2, 0.4]);

/// Где встаёт титр у такого лица, если на кадр посмотрели.
fn stands_at(face: ([f32; 2], [f32; 2])) -> [f32; 2] {
    let sight = sight();
    sight.faces.will_find(&[face]);
    let street = Street::seeing(&sight);
    let (title, input) = street.drops(ON_FACE);
    street.attaches(input);
    street.place_of(title)
}

/// Итог поиска дописывают к правке, которой титр встал на место.
fn search_of(told: &Value) -> Value {
    let mut search = told["search"].clone();
    if search["attach"]["completes"].is_null() {
        search["attach"]["completes"] = told["revision"].clone();
    }
    search
}

/// Программа двумя просьбами делает то же, что рука броском: титр встаёт над лицом сразу, потом едет за ним, а одна отмена снимает всё до самого броска.
#[test]
fn a_title_stands_at_the_face_and_then_follows_it_in_one_undo() {
    let street = Street::seeing(&sight());
    let before = street.bench.document();
    let (title, input) = street.drops(ON_FACE);
    let told_of_place = street.attaches(input);
    assert_eq!(told_of_place["found"], "face");
    let [x, y] = street.place_of(title);
    assert!((x - ON_FACE[0]).abs() < 2.0, "{x}");
    assert!(y < ON_FACE[1] - 108.0, "титр не над лицом: {y}");

    let search = search_of(&told_of_place);
    assert_eq!(search["subject"], "face");
    assert_eq!(search["attach"]["who"]["clip"], named(title));
    let job = street.searches(search);
    street.finds(240, Some(Ok(())));
    assert_eq!(told(street.bench.ended(job))["attached"], true);
    assert_eq!(street.objects(), ["Face 1"]);
    assert!(street.follows(title));
    street.bench.undoes();
    let after = street.bench.document();
    assert_eq!(after.tracks(), before.tracks(), "снялось не всё");
    assert!(after.tracked_objects().iter().next().is_none());
}

/// На лице эффект накрыт овалом и поедет за лицом, на предмете обрезан по нему, и путь ему не нужен: предмет вырезает другая служба.
#[test]
fn an_effect_is_limited_by_what_is_there() {
    for (at, found, shape) in [
        (ON_FACE, "face", MaskShape::Ellipse),
        (ON_THING, "object", MaskShape::Object),
    ] {
        let street = Street::seeing(&sight());
        let effect = street.puts_effect();
        let mut input = street.attaching(at);
        input["clip"] = json!(named(street.clip));
        input["effect"] = json!(format!("effect:{}", effect.value()));
        let told = street.attaches(input.clone());
        assert_eq!(told["found"], found);
        assert_eq!(street.masks_of_effect(), [shape]);
        let mask = told["mask"].as_str().unwrap();
        match shape {
            MaskShape::Ellipse => {
                assert_eq!(told["search"]["attach"]["who"]["mask"]["mask"], mask);
            }
            _ => assert!(told.get("search").is_none(), "{told}"),
        }
        // Эффект на поверхность не кладут.
        input["to"] = json!("surface");
        let refused = street.bench.acts(street.bench.owner, ATTACH, input);
        assert_eq!(refused.unwrap_err().field.as_deref(), Some("to"));
        street.bench.quiet(CUT_OUT);
    }
}

/// На поверхность титр ляжет вместе с привязкой, поэтому двигать его рано: правки нет, а поиск допишут к самому броску. Не скачана сеть — сказано какая.
#[test]
fn a_surface_waits_for_its_path() {
    let sight = sight();
    let label = Quad([[-0.1, -0.06], [0.1, -0.03], [0.1, 0.05], [-0.1, 0.08]]);
    sight.surfaces.will_find(&[label], 0);
    let street = Street::seeing(&sight);
    let (_, mut input) = street.drops([0.0, 0.0]);
    input["to"] = json!("surface");
    let completes = input["completes"].clone();
    let refused = street
        .bench
        .orders(street.bench.owner, ATTACH, input.clone());
    let JobState::Failed { refusal } = street.bench.ended(refused) else {
        panic!("сети нет, а поверхность нашлась");
    };
    assert_eq!(reason(&refusal), reasons::TRACKING_SURFACES_ABSENT);
    assert!(refusal.details["fetch"]["models"].is_array());

    street.downloads_surfaces();
    let before = street.bench.document();
    let told = street.attaches(input);
    assert_eq!(told["found"], "surface");
    assert_eq!(street.bench.document(), before);
    let search = &told["search"];
    assert!(search["surface"].is_array());
    assert_eq!(search["attach"]["completes"], completes);
}

/// Титр бросили на этикетку, и он ляжет на неё, когда найдут путь. А сдвинули его, пока искали, — место решили позже броска: он остаётся там, такого же размера, и едет за этикеткой оттуда.
#[test]
fn a_title_moved_while_its_surface_is_tracked_is_not_laid() {
    for is_moved in [false, true] {
        let sight = sight();
        let label = Quad([[-0.1, -0.06], [0.1, -0.03], [0.1, 0.05], [-0.1, 0.08]]);
        sight.surfaces.will_find(&[label], 0);
        let street = Street::seeing(&sight);
        street.downloads_surfaces();
        let (title, mut input) = street.drops([0.0, 0.0]);
        input["to"] = json!("surface");
        let job = street.searches(search_of(&street.attaches(input)));
        let mut by_hand = street.bench.document().clip(title).unwrap().style().clone();
        if is_moved {
            (by_hand.pos_x, by_hand.pos_y, by_hand.scale) = (123.0, -77.0, 61.0);
            let (clip, style) = (title, by_hand.clone());
            street
                .bench
                .person(EditorCommand::SetClipStyle { clip, style });
            by_hand = street.bench.document().clip(title).unwrap().style().clone();
        }
        street.finds(240, Some(Ok(())));
        assert_eq!(told(street.bench.ended(job))["attached"], true);
        let document = street.bench.document();
        let title = document.clip(title).unwrap();
        assert_eq!(title.style() == &by_hand, is_moved, "{:?}", title.style());
        assert_eq!(title.follow().unwrap().surface, !is_moved);
    }
}

/// Ничего не нашлось — отказ, и титр стоит, где стоял. Лицо просили, а там предмет, — тоже.
#[test]
fn nothing_at_the_point_changes_nothing() {
    let sight = sight();
    let street = Street::seeing(&sight);
    let before = street.bench.document();
    let fails = |input: Value| {
        let job = street.bench.orders(street.bench.owner, ATTACH, input);
        let JobState::Failed { refusal } = street.bench.ended(job) else {
            panic!("нашлось: {:?}", street.bench.job(job).state);
        };
        reason(&refusal).to_owned()
    };
    let mut only_face = street.attaching(ON_THING);
    only_face["to"] = json!("face");
    assert_eq!(fails(only_face), reasons::TRACKING_NOTHING_HERE);
    sight.things.will_find(&[], 0);
    assert_eq!(
        fails(street.attaching(ON_THING)),
        reasons::TRACKING_NOTHING_HERE
    );
    // Стена во всю картинку — не предмет.
    sight.things.will_find(&[1.0], 0);
    assert_eq!(
        fails(street.attaching(ON_THING)),
        reasons::TRACKING_NOTHING_HERE
    );
    // Мимо картинки нет ничего, сколько на неё ни смотри.
    sight.things.will_find(&[0.3], 0);
    assert_eq!(
        fails(street.attaching([-5_000.0, 0.0])),
        reasons::TRACKING_NOTHING_HERE
    );
    assert_eq!(street.bench.document(), before);
}

/// Дорожку заперли: титр с места не сдвинуть, и сказано почему.
#[test]
fn on_a_locked_track_nothing_moves() {
    let street = Street::seeing(&sight());
    let document = street.bench.document();
    let track = document.track_of_clip(street.title).unwrap();
    street.bench.person(EditorCommand::SetTrackState {
        track: track.id(),
        state: TrackState::Lock(true),
    });
    let before = street.bench.document();
    let owner = street.bench.owner;
    let job = street
        .bench
        .orders(owner, ATTACH, street.attaching(ON_FACE));
    let JobState::Failed { refusal } = street.bench.ended(job) else {
        panic!("титр сдвинули на запертой дорожке");
    };
    assert_eq!(reason(&refusal), operations::reasons::TRACK_LOCKED);
    assert_eq!(street.bench.document(), before);
}

/// Что под рукой, заказчик уже знает: на кадр больше не смотрят, и ждать нечего. Взят при этом тот предмет, который он выбрал.
#[test]
fn what_is_seen_already_is_not_looked_for() {
    let sight = sight();
    let street = Street::seeing(&sight);
    let folder = TempDir::new("street-seen");
    let content = street.holds_film(&folder, 1);
    let effect = street.puts_effect();
    let mut input = street.attaching(ON_THING);
    input["clip"] = json!(named(street.clip));
    input["effect"] = json!(format!("effect:{}", effect.value()));
    input["seen"] = json!({
        "subject": "object",
        "media": format!("media:{}", street.video.value()),
        "moment": "1s",
        "content": content.to_string(),
        "corners": [
            { "x": -0.2, "y": -0.1 }, { "x": 0.0, "y": -0.1 },
            { "x": 0.0, "y": 0.1 }, { "x": -0.2, "y": 0.1 },
        ],
        "reading": 2,
    });
    street.attaches(input);
    assert_eq!(sight.looks(), 0, "смотрели зря");
    let document = street.bench.document();
    let effects = document.clip(street.clip).unwrap().effects().instances();
    let object = effects.last().unwrap().masks().masks()[0].object().unwrap();
    assert_eq!(object.reading, Some(2));
    street.bench.quiet(CUT_OUT);
}

/// Лицо увидели на одной картинке, а пока титр ждал места, под точкой оказалась другая: в файле новое видео, сверху лёг другой ролик или прежний сдвинули, и виден другой его кадр. Прежним
/// углам верить нельзя: на кадр смотрят заново, и титр встаёт у того лица, которое там есть. Картинка прежняя — смотреть незачем, даже если правили рядом.
#[test]
fn a_target_seen_on_another_picture_is_looked_for_again() {
    type Meanwhile = fn(&Street, &TempDir);
    let new_film: Meanwhile = |street, folder| {
        street.holds_film(folder, 2);
    };
    let deeds: [(&str, Meanwhile, bool); 4] = [
        ("другое видео в файле", new_film, true),
        ("другой ролик сверху", |street, _| street.covers(), true),
        ("другой кадр", |street, _| street.slips(), true),
        ("правка рядом", |street, _| street.dims(), false),
    ];
    for (what, meanwhile, is_another) in deeds {
        let sight = sight();
        let street = Street::seeing(&sight);
        let folder = TempDir::new("street-swapped");
        let content = street.holds_film(&folder, 1);
        let (title, input) = street.drops_on_seen_face(content);
        sight.faces.will_find(&[MOVED_FACE]);
        let customer = Customer::of(&street.bench);
        street.bench.host.refuse_edits(NoEdits::Ending);
        let action = customer.action(ATTACH, "pursued", input);
        let (variant, former) = (VariantId::MAIN, Former::NamedIn("repeats"));
        let pursued = customer.clerk.pursue(action, Pursuit { variant, former });
        until("работы", || pursued.is_placed());
        meanwhile(&street, &folder);
        street.bench.host.accept_edits(NoEdits::Ending);
        let end = customer.end(&pursued);
        assert!(matches!(end, JobState::Done { .. }), "{what}: {end:?}");
        assert_eq!(sight.looks() > 0, is_another, "{what}");
        let face = if is_another { MOVED_FACE } else { FACE };
        let [own, expected] = [street.place_of(title), stands_at(face)];
        let is_there = (own[0] - expected[0]).hypot(own[1] - expected[1]) < 0.01;
        assert!(is_there, "{what}: {own:?} {expected:?}");
    }
}

/// Файл подменили раньше просьбы, и проект об этом ещё не знает, или диск о нём молчит. «Неизвестно» — не «прежний»: на кадр смотрят, и титр встаёт у того лица, которое там видно.
#[test]
fn a_target_is_not_trusted_when_the_disk_does_not_confirm_its_film() {
    for is_silent in [false, true] {
        let sight = sight();
        let street = Street::seeing(&sight);
        let folder = TempDir::new("street-unsure");
        // Слежение за файлами увидело бы подмену само. Такой файл читают, пока не остановят, и проект о ней не узнаёт.
        let file = folder.file(&format!("{}.mp4", fake::ENDLESS));
        let content = street.holds_film_in(&file, 1);
        let (title, input) = street.drops_on_seen_face(content);
        sight.faces.will_find(&[MOVED_FACE]);
        if is_silent {
            // Файл на месте, но прочесть его самим не дают: о содержимом диск молчит.
            let closed = std::os::unix::fs::PermissionsExt::from_mode(0o000);
            std::fs::set_permissions(&file, closed).unwrap();
        } else {
            puts_film(&file, 2);
        }
        street.attaches(input);
        assert_eq!(sight.looks(), 1, "молчит: {is_silent}");
        assert_eq!(street.place_of(title), stands_at(MOVED_FACE));
    }
}

/// Пока на кадр смотрят, титр убрали, отменили бросок или разрезали — ставить больше нечего. Подрезали край — это всё тот же титр.
#[test]
fn a_clip_gone_or_cut_meanwhile_is_left_alone() {
    type Meanwhile = fn(&Street, ClipId);
    let deeds: [(Meanwhile, bool); 4] = [
        (|street, clip| street.deletes(clip), false),
        (|street, _| street.bench.undoes(), false),
        (|street, clip| street.splits(clip, seconds(3)), false),
        (|street, clip| street.trims(clip, seconds(3)), true),
    ];
    for (number, (meanwhile, stays)) in deeds.into_iter().enumerate() {
        let sight = sight();
        sight.faces.state().is_slow = true;
        let street = Street::seeing(&sight);
        let (title, input) = street.drops(ON_FACE);
        let job = street.bench.orders(street.bench.owner, ATTACH, input);
        street.bench.wait(job, "взгляда", |_| sight.looks() == 1);
        meanwhile(&street, title);
        let before = street.bench.document();
        sight.faces.state().is_slow = false;
        let ended = street.bench.ended(job);
        if stays {
            assert!(
                matches!(ended, JobState::Done { .. }),
                "{number}: {ended:?}"
            );
            continue;
        }
        assert_eq!(ended, JobState::Outdated, "{number}");
        assert_eq!(street.bench.document(), before, "{number}");
    }
}

/// То же, пока ищут путь. К отменённому броску ничего не дописывают, разрезанному путь не достаётся, а подрезанный титр едет за целью.
#[test]
fn a_path_finds_only_the_clip_it_was_sought_for() {
    type Meanwhile = fn(&Street, ClipId);
    let deeds: [(Meanwhile, bool); 4] = [
        (|street, clip| street.deletes(clip), false),
        (|street, _| street.bench.undoes(), false),
        (|street, clip| street.splits(clip, seconds(3)), false),
        (|street, clip| street.trims(clip, seconds(3)), true),
    ];
    for (number, (meanwhile, follows)) in deeds.into_iter().enumerate() {
        let street = Street::seeing(&sight());
        let (title, input) = street.drops(ON_FACE);
        let job = street.searches(search_of(&street.attaches(input)));
        street.finds(60, None);
        meanwhile(&street, title);
        if follows {
            street.finds(240, Some(Ok(())));
            assert_eq!(told(street.bench.ended(job))["attached"], true);
            assert!(street.follows(title));
            continue;
        }
        assert_eq!(street.bench.ended(job), JobState::Outdated, "{number}");
        assert!(street.objects().is_empty(), "{number}");
    }
}

/// Сеть занята чужим поиском, а брошенное встаёт сразу: рука у этой службы своя. Остановили её — кадр отпускают.
#[test]
fn it_neither_waits_for_a_search_nor_outlives_a_stop() {
    let sight = sight();
    let street = Street::seeing(&sight);
    let search = street.searches(street.input());
    let told = street.attaches(street.attaching(ON_FACE));
    assert_eq!(told["found"], "face");
    assert!(!street.bench.job(search).state.is_over());

    sight.faces.state().is_slow = true;
    let owner = street.bench.owner;
    let job = street
        .bench
        .orders(owner, ATTACH, street.attaching(ON_FACE));
    street.bench.wait(job, "взгляда", |_| sight.looks() == 2);
    let session = street.bench.host.session();
    session.cancel_job(owner, job).unwrap();
    assert_eq!(street.bench.ended(job), JobState::Cancelled);
    street.bench.quiet(ATTACH);
    session.cancel_job(owner, search).unwrap();
    street.bench.quiet(SEARCH);
}

/// Титр встал у лица, а ролик переехал раньше, чем за ним поехали. Путь ищут в том же ролике на новом месте, а в другом — нет: лицо видели не на нём.
#[test]
fn a_path_is_sought_in_the_film_the_face_was_seen_in() {
    for is_other in [false, true] {
        let street = Street::seeing(&sight());
        let folder = TempDir::new("street-attached");
        let moves_to = |name: &str, film: u8| {
            let file = folder.file(name);
            std::fs::write(&file, vec![film; 300_000]).unwrap();
            street.bench.person(EditorCommand::RelinkMediaSource {
                media: street.video,
                path: file.to_str().unwrap().to_owned(),
            });
        };
        moves_to("street.mp4", 1);
        let (title, input) = street.drops(ON_FACE);
        let search = search_of(&street.attaches(input));
        moves_to("moved.mp4", if is_other { 2 } else { 1 });
        if is_other {
            let job = street.bench.orders(street.bench.owner, SEARCH, search);
            assert_eq!(why(&street.bench.ended(job)), "media.file_changed");
            assert!(street.orders().is_empty());
            continue;
        }
        let job = street.searches(search);
        street.finds(240, Some(Ok(())));
        assert_eq!(told(street.bench.ended(job))["attached"], true);
        assert!(street.follows(title));
    }
}

/// Едет ли за лицом каждая из масок на ролике и его половинах.
fn led_masks(street: &Street) -> Vec<bool> {
    let document = street.bench.document();
    let clips = document.clips_everywhere();
    let effects = clips.flat_map(|clip| clip.effects().instances());
    let masks = effects.flat_map(|effect| effect.masks().masks());
    masks.map(|mask| mask.follow().is_some()).collect()
}

/// Размывает лицо на ролике. Ответ — что рассказала привязка.
fn blurs_the_face(street: &Street) -> Value {
    let effect = street.puts_effect();
    let mut input = street.attaching(ON_FACE);
    input["clip"] = json!(named(street.clip));
    input["effect"] = json!(format!("effect:{}", effect.value()));
    street.attaches(input)
}

/// Лицо размыли, а ролик разрезали раньше, чем попросили о пути. Путь достался бы одной половине, а на второй размытие стояло бы на месте и открыло лицо. Искали только ради него, `completes`, —
/// не ищут вовсе и говорят почему. Нужен и сам предмет — его находят, но не ведут ни одну половину и говорят об этом.
#[test]
fn a_blur_cut_before_its_path_is_asked_for_is_not_half_led() {
    for completes in [true, false] {
        let street = Street::seeing(&sight());
        let told = blurs_the_face(&street);
        street.splits(street.clip, seconds(3));
        if completes {
            let refused = (street.bench).acts(street.bench.owner, SEARCH, search_of(&told));
            assert_eq!(reason(&refused.unwrap_err()), "tracking.clip_cut");
        } else {
            let job = street.searches(told["search"].clone());
            street.finds(240, Some(Ok(())));
            let told = super::objects::told(street.bench.ended(job));
            assert_eq!(told["attached"], false);
        }
        assert_eq!(led_masks(&street), [false, false], "{completes}");
    }
}

/// Путь для размытия попросили отдельно, и разрезали ролик уже посреди поиска. Найденное не пропадает, но одну половину за ним не ведут, и об этом сказано: обе ждут, чтобы их привязали.
#[test]
fn a_blur_cut_during_its_search_is_told_to_be_left() {
    let street = Street::seeing(&sight());
    let mut search = blurs_the_face(&street)["search"].clone();
    search.as_object_mut().unwrap().remove("repeats");
    let job = street.searches(search);
    street.splits(street.clip, seconds(3));
    street.finds(240, Some(Ok(())));
    let told = told(street.bench.ended(job));
    assert_eq!(led_masks(&street), [false, false]);
    assert_eq!(told["attached"], false);
    assert_eq!(street.objects().len(), 1);
}

/// Поверх лица положили копию того же ролика. Ехать за тем, что на нём самом, клип не может, и отказала бы в этом вторая работа, когда первая его уже сдвинула и сжала. Отказывает первая, сразу:
/// клип там, где его отпустили, и на кадр не смотрели.
#[test]
fn a_copy_of_the_same_film_is_refused_before_it_is_moved() {
    for to in ["thing", "face"] {
        let sight = sight();
        let street = Street::seeing(&sight);
        let whole = TimeRange::new(Time::ZERO, seconds(8)).unwrap();
        let spec = ClipSpec::media("copy", street.video, whole, Time::ZERO, Speed::NORMAL);
        street.bench.person(EditorCommand::ConnectClip { spec });
        let before = street.bench.document();
        let mut clips = before.clips_everywhere();
        let copy = clips.find(|clip| clip.name() == "copy").unwrap().id();
        let mut input = street.attaching(ON_FACE);
        input["clip"] = json!(named(copy));
        input["to"] = json!(to);
        let refused = street.bench.acts(street.bench.owner, ATTACH, input);
        let refused = refused.expect_err("клип сдвинули бы зря");
        assert_eq!(reason(&refused), "follow.rejected");
        assert_eq!(sight.looks(), 0);
        assert_eq!(street.bench.document(), before);
    }
}

/// Титр просили не сдвигать, и первая работа ничего не изменила: своей версии у неё нет. Путь ложится отдельной записью, и отмена не трогает чужую правку, которая была до неё.
#[test]
fn a_path_is_never_added_to_an_edit_of_something_else() {
    let street = Street::seeing(&sight());
    street.dims();
    let mut input = street.attaching(ON_FACE);
    input["stance"] = json!("stays");
    let told = street.attaches(input);
    let job = street.searches(search_of(&told));
    street.finds(240, Some(Ok(())));
    super::objects::told(street.bench.ended(job));
    assert!(street.follows(street.title));
    street.bench.undoes();
    assert!(!street.follows(street.title));
    let document = street.bench.document();
    let opacity = document.clip(street.clip).unwrap().style().opacity;
    assert!((opacity - 50.0).abs() < 1e-3, "отменили и чужое: {opacity}");
}

/// Титр бросили на лицо и, пока его искали, оттащили в сторону. Место решили позже броска, и оно остаётся, а за лицом титр едет оттуда, где его поставили. Так же и когда под точкой сменилась
/// картинка и искали дважды.
#[test]
fn a_title_dragged_away_meanwhile_keeps_its_place_and_follows_from_there() {
    for is_repeated in [false, true] {
        let street = Street::seeing(&sight());
        let (title, input) = street.drops(ON_FACE);
        let customer = Customer::of(&street.bench);
        street.bench.host.refuse_edits(NoEdits::Ending);
        let action = customer.action(ATTACH, "pursued", input);
        let (variant, former) = (VariantId::MAIN, Former::NamedIn("repeats"));
        let pursued = customer.clerk.pursue(action, Pursuit { variant, former });
        until("работы", || pursued.is_placed());
        let mut style = street.bench.document().clip(title).unwrap().style().clone();
        [style.pos_x, style.pos_y] = [-300.0, 200.0];
        let clip = title;
        street
            .bench
            .person(EditorCommand::SetClipStyle { clip, style });
        if is_repeated {
            street.slips();
        }
        street.bench.host.accept_edits(NoEdits::Ending);
        let told = told(customer.end(&pursued));
        assert_eq!(street.place_of(title), [-300.0, 200.0], "{is_repeated}");
        let job = street.searches(search_of(&told));
        street.finds(240, Some(Ok(())));
        super::objects::told(street.bench.ended(job));
        assert!(street.follows(title), "{is_repeated}");
        assert_eq!(street.place_of(title), [-300.0, 200.0], "{is_repeated}");
    }
}

/// Один ролик в кадре дважды: ближняя к титру копия крупная и слева, дальняя мелкая и справа. Лицо показали на дальней, и титр едет за нею, хотя ближняя тоже его показывает: едут они по-разному.
/// Дальнюю разрезали — едет за её половинами. Убрали — берут ближайшую, какая есть.
#[test]
fn a_title_follows_the_copy_its_face_was_shown_on() {
    let street = Street::seeing(&sight());
    let places = |clip, scale: f32, x: f32| {
        let mut style = street.bench.document().clip(clip).unwrap().style().clone();
        style.scale = scale;
        style.pos_x = x;
        street
            .bench
            .person(EditorCommand::SetClipStyle { clip, style });
    };
    let far = street.clip;
    places(far, 25.0, 600.0);
    let whole = TimeRange::new(Time::ZERO, seconds(8)).unwrap();
    let spec = ClipSpec::media("near", street.video, whole, Time::ZERO, Speed::NORMAL);
    street.bench.person(EditorCommand::ConnectClip { spec });
    let document = street.bench.document();
    let near = document.clips_everywhere().find(|own| own.name() == "near");
    let near = near.unwrap().id();
    places(near, 50.0, -480.0);

    let (title, input) = street.drops([600.0 + 0.25 * ON_FACE[0], 0.25 * ON_FACE[1]]);
    let told = street.attaches(input);
    let job = street.searches(search_of(&told));
    street.finds(240, Some(Ok(())));
    super::objects::told(street.bench.ended(job));
    // На сколько титр уехал к этой секунде.
    let drift = |at: i64| {
        let document = street.bench.document();
        let sights = document.sights_of(title, &Knowledge::default());
        let title = document.clip(title).unwrap();
        let x = |at| title.shown_style_at(seconds(at), &sights).pos_x;
        x(at) - x(1)
    };
    let both = [2, 6].map(drift);
    assert!(both[1] > both[0] + 5.0, "{both:?}");
    street.splits(far, seconds(4));
    assert_eq!([2, 6].map(drift), both, "половины");
    street.bench.undoes();
    street.deletes(near);
    assert_eq!([2, 6].map(drift), both, "ехал за ближней копией");
    street.bench.undoes();
    street.deletes(far);
    let other = drift(6);
    assert!((other - both[1] * 2.0).abs() < 1.0, "{other} {both:?}");
}
