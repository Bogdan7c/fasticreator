//! Образец каждого действия и каждой работы, как пример у операции языка: вход, с которым просьба исполняется на одном и том же фильме, и чем она кончается. Имя без
//! образца роняет проверку.
use super::super::{
    seconds,
    speaker::Speaker,
    start::{Start, TONE, id},
};
use crate::{
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::Project,
    },
    session::{
        services::media::fake::{CITIES, SUN, with_pages},
        works::fake::voice,
    },
    test_support::{DirectEdits as _, TempDir, sample_effect},
};
use media_engine::recording::{OfShown, leave_unfinished, restore, sign_of, unfinished_in};
use protocol::{JobId, VariantId};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Ветка, которую заводит первый образец.
const OTHER: VariantId = VariantId(2);
/// Имя эффекта-образца, оно же имя его папки.
const OWN_EFFECT: &str = "anamorphic-flare";
/// Куда писать нельзя: такой папки нет.
const NOWHERE: &str = "/nonexistent/film.mp4";
/// Папка, где лежит запись голоса, которую никто не дописал.
const VOICES: &str = "voices";

/// Фильм, на котором исполняются все образцы, и файлы, которые они читают.
pub(super) struct Film {
    pub(super) project: Project,
    /// Здесь лежат файлы, одни на все дороги.
    files: TempDir,
    title: String,
    tone: String,
    street: String,
    mask: String,
    car: String,
    drawing: String,
    table: String,
    lost: String,
    sound: String,
    video: String,
    effect: String,
}

impl Film {
    pub(super) fn new() -> Self {
        let files = TempDir::new("road-files");
        std::fs::copy(voice(), files.file("voice.wav")).unwrap();
        for (name, content) in [
            ("sun.svg", SUN.to_owned()),
            ("moon.svg", SUN.replace("ff7a3d", "0000ff")),
            ("cities.csv", CITIES.to_owned()),
            ("towns.csv", "City;People\nOdesa;1 010 000\n".to_owned()),
        ] {
            std::fs::write(files.file(name), content).unwrap();
        }
        // Одна на всех: когда запись сделана, дороги обязаны назвать одинаково.
        leave_unfinished(&files.file(VOICES), 1);
        let start = Start::with_a_lost_car();
        let shown = json!({
            "shape": "object",
            "object": { "shown_at": "0s", "clues": [{ "at": [0.5, 0.5], "side": "object" }] },
        });
        let shown = json!({ "clip": id(start.street_clip()), "owner": "clip", "mask": shown });
        let captions = json!({ "captions": [
            { "text": "раз два", "timeline": { "start": "1s", "end": "2s" } },
        ]});
        let mut start = start.prepared(&[("mask.add", shown), ("captions.place", captions)]);
        // Свой эффект, которого программа ещё не видела: его и пробуют.
        let street = start.street_clip();
        let effect = start.project.add_clip_effect(street, sample_effect());
        let effect = effect.unwrap();
        let mut tones = start.project.media_sources().iter();
        let sound = tones.find(|own| own.name() == TONE).unwrap().id();
        let heard = MediaStreams::only(MediaKind::Audio);
        let lost = MediaSourceSpec::new("lost.wav", heard, seconds(1.0));
        let lost = lost.with_path(files.file("lost.wav").to_str().unwrap());
        let lost = start.project.add_source(lost).unwrap();
        start.project = with_pages(
            start.project,
            &files.file("sun.svg"),
            &files.file("cities.csv"),
        );
        let (clip, mask) = start.shown_object();
        let project = &start.project;
        let car = project.tracked_objects().iter().next().unwrap().id();
        let drawing = project.compounds().iter().next().unwrap().id();
        let table = project.tables().iter().next().unwrap().id();
        Self {
            title: id(start.title),
            tone: id(start.tone),
            street: id(clip),
            mask: format!("mask:{}", mask.value()),
            car: format!("tracked_object:{}", car.value()),
            drawing: format!("compound:{}", drawing.value()),
            table: format!("table:{}", table.value()),
            lost: format!("media:{}", lost.value()),
            sound: format!("media:{}", sound.value()),
            effect: format!("effect:{}", effect.value()),
            video: format!("media:{}", start.street.unwrap().value()),
            project: start.project,
            files,
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.files.file(name)
    }
}

/// Где идёт образец: фильм у всех дорог один, а папка, куда пишут, у каждой своя.
#[derive(Clone, Copy)]
pub(super) struct Scene<'a> {
    pub(super) film: &'a Film,
    pub(super) folder: &'a Path,
}

impl Scene<'_> {
    fn out(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }
}

/// Чем просьба кончается. Отказ и неудача — тоже образцы: программе важно и то, что ей ответят.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ends {
    Done,
    Refused(&'static str),
}

/// Что выходит у отдельного процесса: там нет ни подставных исполнителей, ни видеокарты, ни моделей.
#[derive(Clone, Copy, Debug)]
pub(super) enum Apart {
    /// Ровно то же.
    Same,
    /// Честный отказ этой причиной. Проекта он не касается.
    Refused(&'static str),
}

const NO_CARD: Apart = Apart::Refused("card.not_opened");
/// Инженерное право и микрофон ключами запуска не дают.
const NOT_GRANTED: Apart = Apart::Refused("right.not_granted");

/// Чтение и его вход.
type Reading = (&'static str, fn(Scene<'_>) -> Value);

pub(super) struct Act {
    pub(super) name: &'static str,
    /// Что программа делает до этого.
    pub(super) first: fn(&mut dyn Speaker, Scene<'_>),
    /// Вход. Версии у каждой дороги свои, и берёт она их чтением.
    pub(super) input: fn(&mut dyn Speaker, Scene<'_>) -> Value,
    /// Что программа делает сразу после, пока шаг не кончился.
    pub(super) then: fn(&mut dyn Speaker, Scene<'_>),
    pub(super) ends: Ends,
    /// Каким чтением сделанное видно, если в проекте его нет.
    pub(super) shown_by: Option<Reading>,
    /// Файл, в котором проект живёт после этого.
    pub(super) moves_to: Option<&'static str>,
    pub(super) apart: Apart,
}

impl Act {
    /// Правки в истории нет, а файл проекта другой: в нём лежат ветки, и открытым может стать совсем другой проект.
    pub(super) fn changes_the_file(&self) -> bool {
        self.name.starts_with("variant.") || self.moves_to.is_some()
    }

    /// Новости, которые обязаны прийти, но не сразу.
    pub(super) fn awaited(&self) -> &'static [&'static str] {
        match self.name {
            "settings.set" | "settings.reset" => &["settings_changed"],
            "shelf.put" | "shelf.rename" | "shelf.remove" | "shelf.import" => &["shelf_changed"],
            _ => &[],
        }
    }
}

/// Просьба без особенностей: исполняется и у всех одна.
const PLAIN: Act = Act {
    name: "",
    first: |_, _| (),
    input: |_, _| json!({}),
    then: |_, _| (),
    ends: Ends::Done,
    shown_by: None,
    moves_to: None,
    apart: Apart::Same,
};

fn does(speaker: &mut dyn Speaker, action: &str, input: Value) -> Value {
    let told = speaker.does(action, input);
    told.unwrap_or_else(|refusal| panic!("{action}: {refusal:?}"))
}

fn edits(speaker: &mut dyn Speaker, variant: VariantId, operation: &'static str, input: Value) {
    let done = speaker.package(variant, &[(operation, input)]);
    done.unwrap_or_else(|refusal| panic!("{operation}: {refusal:?}"));
}

/// Исполняются по порядку: следующему нужно сделанное прежними.
pub(super) fn all() -> Vec<Act> {
    let mut all = variants();
    all.extend(files());
    all.extend(program());
    all.extend(services());
    // Последними: после них открыт другой файл.
    all.extend(project());
    all
}

fn variants() -> Vec<Act> {
    let shown_by: Option<Reading> = Some(("variant.list", |_| json!({})));
    vec![
        Act {
            name: "variant.make",
            input: |_, _| json!({ "name": "Bright" }),
            shown_by,
            ..PLAIN
        },
        Act {
            name: "variant.rename",
            input: |speaker, _| {
                let at = speaker.revision(OTHER);
                json!({ "variant": OTHER, "at": at, "name": "Brighter" })
            },
            shown_by,
            ..PLAIN
        },
        Act {
            name: "variant.choose",
            input: |_, _| json!({ "variant": OTHER }),
            // Дальше все снова смотрят на главную.
            then: |speaker, _| {
                does(
                    speaker,
                    "variant.choose",
                    json!({ "variant": VariantId::MAIN }),
                );
            },
            shown_by,
            ..PLAIN
        },
        Act {
            name: "variant.accept",
            first: |speaker, _| edits(speaker, OTHER, "marker.add", json!({ "at": "2s" })),
            input: |speaker, _| {
                json!({
                    "from": OTHER,
                    "at": speaker.revision(OTHER),
                    "into": VariantId::MAIN,
                    "into_at": speaker.revision(VariantId::MAIN),
                })
            },
            ..PLAIN
        },
        Act {
            name: "variant.remove",
            input: |speaker, _| {
                json!({
                    "variant": OTHER,
                    "at": speaker.revision(OTHER),
                    "into_at": speaker.revision(VariantId::MAIN),
                })
            },
            shown_by,
            ..PLAIN
        },
        Act {
            name: "history.revert",
            first: |speaker, _| {
                edits(
                    speaker,
                    VariantId::MAIN,
                    "marker.add",
                    json!({ "at": "3s" }),
                );
            },
            input: |speaker, _| {
                let past = speaker.read("history.list", json!({}));
                json!({ "edit": past[0]["revision"], "reach": "this_edit" })
            },
            ..PLAIN
        },
    ]
}

fn files() -> Vec<Act> {
    vec![
        Act {
            name: "media.source.relink",
            input: |_, scene| json!({ "media": scene.film.lost, "path": scene.film.file("voice.wav") }),
            ..PLAIN
        },
        Act {
            name: "media.source.renew",
            input: |_, scene| json!({ "media": scene.film.sound }),
            ..PLAIN
        },
        Act {
            name: "media.source.check",
            input: |_, _| json!({}),
            ..PLAIN
        },
        Act {
            name: "media.import",
            input: |_, scene| json!({ "paths": [scene.film.file("voice.wav")] }),
            ..PLAIN
        },
        Act {
            name: "drawing.import",
            input: |_, scene| json!({ "paths": [scene.film.file("moon.svg")] }),
            ..PLAIN
        },
        Act {
            name: "drawing.refresh",
            input: |_, scene| json!({ "graphic": scene.film.drawing, "path": scene.film.file("moon.svg") }),
            ..PLAIN
        },
        Act {
            name: "table.import",
            input: |_, scene| json!({ "paths": [scene.film.file("towns.csv")] }),
            ..PLAIN
        },
        Act {
            name: "table.refresh",
            input: |_, scene| json!({ "table": scene.film.table, "path": scene.film.file("towns.csv") }),
            ..PLAIN
        },
        Act {
            name: "captions.export",
            input: |_, scene| json!({ "path": scene.out("film.srt") }),
            ..PLAIN
        },
    ]
}

/// Настройки, полки, дела и записи: проекта они не касаются.
fn program() -> Vec<Act> {
    const PAUSES: &str = "playback.pause_on_scrub";
    let setting: Option<Reading> = Some(("settings.get", |_| json!({ "names": [PAUSES] })));
    let styles: Option<Reading> = Some(("shelf.list", |_| json!({ "shelf": "title_styles" })));
    vec![
        Act {
            name: "settings.set",
            input: |_, _| json!({ "values": { PAUSES: false } }),
            shown_by: setting,
            ..PLAIN
        },
        Act {
            name: "settings.reset",
            input: |_, _| json!({ "names": [PAUSES] }),
            shown_by: setting,
            ..PLAIN
        },
        Act {
            name: "shelf.put",
            input: |_, scene| json!({ "shelf": "title_styles", "name": "Guest", "from": scene.film.title }),
            shown_by: styles,
            ..PLAIN
        },
        Act {
            name: "shelf.rename",
            input: |_, _| json!({ "shelf": "title_styles", "name": "Guest", "to": "Host" }),
            shown_by: styles,
            ..PLAIN
        },
        Act {
            name: "shelf.remove",
            input: |_, _| json!({ "shelf": "title_styles", "name": "Host" }),
            shown_by: styles,
            ..PLAIN
        },
        Act {
            name: "shelf.export",
            input: |_, scene| json!({ "shelf": "effects", "from": scene.film.effect, "path": scene.folder }),
            ..PLAIN
        },
        Act {
            name: "shelf.import",
            input: |_, scene| json!({ "shelf": "effects", "path": scene.out(OWN_EFFECT) }),
            shown_by: Some(("shelf.list", |_| json!({ "shelf": "effects" }))),
            ..PLAIN
        },
        Act {
            name: "job.cancel",
            // Работа уже кончилась: успеет ли отмена к живой, решали бы часы.
            input: |speaker, scene| {
                let order = json!({ "path": scene.out("again.srt") });
                let job = does(speaker, "captions.export", order)["job"].clone();
                speaker.ended(JobId(job.as_u64().unwrap()));
                json!({ "job": job })
            },
            ends: Ends::Refused("job.is_over"),
            ..PLAIN
        },
        Act {
            name: "diagnostics.save_report",
            input: |_, scene| json!({ "incident": 1, "path": scene.out("report.json") }),
            ends: Ends::Refused("recording.off"),
            apart: Apart::Refused("incident.gone"),
            ..PLAIN
        },
        Act {
            name: "models.fetch",
            input: |_, _| json!({ "models": ["no-such-model"] }),
            ends: Ends::Refused("model.unknown"),
            ..PLAIN
        },
        Act {
            name: "export.video",
            input: |_, _| json!({ "path": NOWHERE }),
            ends: Ends::Refused("export.no_folder"),
            ..PLAIN
        },
        Act {
            name: "export.retry",
            input: |_, _| json!({ "export": 1 }),
            ends: Ends::Refused("not_found"),
            ..PLAIN
        },
    ]
}

/// Службы: у прямого вызова и у службы рядом исполнители подставные и одинаковые, а у отдельного процесса — настоящие.
fn services() -> Vec<Act> {
    vec![
        Act {
            name: "sound.balance",
            input: |_, _| json!({ "loudness": -16.0 }),
            ..PLAIN
        },
        Act {
            name: "speech.stop",
            ..PLAIN
        },
        Act {
            name: "speech.transcribe",
            ends: Ends::Refused("speech.model_missing"),
            ..PLAIN
        },
        Act {
            name: "sound.hear",
            input: |_, scene| json!({ "sound": { "media": scene.film.sound } }),
            ..PLAIN
        },
        Act {
            name: "voice.find_unfinished",
            input: |_, scene| json!({ "folders": [scene.film.file(VOICES)] }),
            apart: NOT_GRANTED,
            ..PLAIN
        },
        Act {
            name: "voice.restore",
            // Возвращённой записи на прежнем месте уже нет, поэтому у каждой дороги она своя.
            input: |_, scene| {
                let file = leave_unfinished(&scene.out(VOICES), 1);
                json!({ "file": file, "sign": sign_of(&file) })
            },
            apart: NOT_GRANTED,
            ..PLAIN
        },
        Act {
            name: "voice.discard",
            // Убранной записи на прежнем месте тоже нет.
            input: |_, scene| {
                let file = leave_unfinished(&scene.out(VOICES), 1);
                let found = unfinished_in(&scene.out(VOICES)).unwrap();
                let own = found.iter().find(|own| own.path == file).unwrap();
                json!({ "file": file, "sign": own.sign })
            },
            apart: NOT_GRANTED,
            ..PLAIN
        },
        Act {
            name: "voice.set_aside",
            input: |_, scene| {
                let file = leave_unfinished(&scene.out(VOICES), 1);
                let OfShown::Done(restored) = restore(&file, &sign_of(&file), &|_| false).unwrap()
                else {
                    unreachable!("её и показывали");
                };
                json!({ "file": restored })
            },
            apart: NOT_GRANTED,
            ..PLAIN
        },
        Act {
            name: "voice.clean",
            first: |speaker, scene| {
                let care = json!({ "evenness": 0.0, "cleaning": 50.0 });
                let input = json!({ "clip": scene.film.tone, "care": care });
                edits(speaker, VariantId::MAIN, "clip.set_voice_care", input);
            },
            input: |_, scene| json!({ "clip": scene.film.tone }),
            apart: NO_CARD,
            ..PLAIN
        },
        Act {
            name: "color.match",
            input: |_, scene| {
                // От тёмного к светлому, с уклоном в красное.
                let bands = (1..=6).map(|step| {
                    let light = f64::from(step) / 8.0;
                    json!({ "color": [light + 0.1, light, light - 0.1], "spread": 0.05 })
                });
                let bands: Vec<Value> = bands.collect();
                json!({
                    "clip": scene.film.street,
                    "at": "3s",
                    "sample": { "from": "measured", "bands": bands },
                })
            },
            apart: NO_CARD,
            ..PLAIN
        },
        Act {
            name: "effect.check",
            input: |speaker, _| {
                let known = speaker.read("effect.trials", json!({}));
                json!({ "effect": known[0]["effect"] })
            },
            apart: NO_CARD,
            ..PLAIN
        },
        Act {
            name: "tracking.object.search",
            input: |_, scene| {
                json!({
                    "source": scene.film.video,
                    "drawn_at": "0s",
                    "outline": {
                        "center": { "x": 0.0, "y": 0.0 },
                        "size": { "x": 0.25, "y": 0.125 },
                        "rotation": 0.0,
                    },
                    "attach": { "who": { "clip": scene.film.title }, "at": "2s" },
                })
            },
            apart: NO_CARD,
            ..PLAIN
        },
        Act {
            name: "tracking.attach",
            // Титр у лица, которое видно правее середины.
            input: |_, scene| {
                json!({
                    "clip": scene.film.title,
                    "at": "3s",
                    "point": { "x": 288.0, "y": 0.0 },
                })
            },
            apart: NO_CARD,
            ..PLAIN
        },
        Act {
            name: "tracking.object.repair",
            input: |_, scene| json!({ "object": scene.film.car, "at": "1s" }),
            apart: NO_CARD,
            ..PLAIN
        },
        Act {
            name: "tracking.object.track_again",
            input: |_, scene| json!({ "object": scene.film.car }),
            apart: NO_CARD,
            ..PLAIN
        },
        Act {
            name: "tracking.surface.cover",
            first: |speaker, scene| {
                let place =
                    json!({ "place": { "x": 0.0, "y": 0.0 }, "rotation": 0.0, "scale": 1.0 });
                let corners = json!([
                    { "x": -0.1, "y": -0.1 }, { "x": 0.1, "y": -0.1 },
                    { "x": 0.1, "y": 0.1 }, { "x": -0.1, "y": 0.1 },
                ]);
                let follow = json!({
                    "object": scene.film.car, "home": place, "home_corners": corners,
                    "surface": true, "goes_behind": true,
                });
                let input = json!({ "clip": scene.film.title, "follow": follow, "seen_at": "2s" });
                edits(speaker, VariantId::MAIN, "tracking.follow", input);
            },
            input: |_, scene| json!({ "clip": scene.film.title }),
            apart: NO_CARD,
            ..PLAIN
        },
        Act {
            name: "masks.pick",
            input: |_, scene| {
                json!({
                    "clip": scene.film.street,
                    "at": "3s",
                    "points": [{ "at": { "x": 0.0, "y": 0.0 } }],
                })
            },
            apart: NO_CARD,
            ..PLAIN
        },
        Act {
            name: "masks.cut_out",
            input: |_, scene| json!({ "clip": scene.film.street, "mask": scene.film.mask }),
            shown_by: Some((
                "masks.progress",
                |scene| json!({ "clip": scene.film.street }),
            )),
            apart: Apart::Refused("masks.model_absent"),
            ..PLAIN
        },
        Act {
            name: "stabilize.study",
            first: |speaker, scene| {
                let wish = json!({ "mode": "smooth", "strength": 50.0, "most_zoom": 15.0 });
                let input = json!({ "clip": scene.film.street, "steadiness": wish });
                edits(speaker, VariantId::MAIN, "clip.set_steadiness", input);
            },
            input: |_, scene| json!({ "clip": scene.film.street }),
            shown_by: Some((
                "stabilize.progress",
                |scene| json!({ "clip": scene.film.street }),
            )),
            apart: NO_CARD,
            ..PLAIN
        },
        Act {
            name: "diagnostics.capture",
            ends: Ends::Refused("recording.off"),
            apart: NOT_GRANTED,
            ..PLAIN
        },
        Act {
            name: "cache.measure",
            input: |_, _| json!({}),
            apart: NOT_GRANTED,
            ..PLAIN
        },
        Act {
            name: "proxy.try",
            ends: Ends::Refused("cache.trial_broke"),
            apart: NOT_GRANTED,
            ..PLAIN
        },
        Act {
            name: "cache.prepare",
            input: |_, _| {
                let range = json!({ "start": "0s", "end": "1s" });
                json!({ "frames": { "range": range } })
            },
            apart: NOT_GRANTED,
            ..PLAIN
        },
        // В монтаже никто не падает: закреплять, убирать и везти нечего.
        Act {
            name: "physics.keep",
            ends: Ends::Refused("physics.nothing"),
            ..PLAIN
        },
        Act {
            name: "physics.forget",
            ..PLAIN
        },
        Act {
            name: "physics.move",
            ..PLAIN
        },
        Act {
            name: "cache.forget",
            ends: Ends::Refused("cache.nothing_waits"),
            input: |_, _| json!({ "request": 1 }),
            ..PLAIN
        },
        Act {
            name: "cache.clear",
            input: |_, _| json!({ "kinds": ["frames"] }),
            apart: NOT_GRANTED,
            ..PLAIN
        },
        Act {
            name: "cache.tidy",
            apart: NOT_GRANTED,
            ..PLAIN
        },
    ]
}

fn project() -> Vec<Act> {
    vec![
        Act {
            name: "project.save",
            first: |speaker, _| {
                edits(
                    speaker,
                    VariantId::MAIN,
                    "marker.add",
                    json!({ "at": "1s" }),
                );
            },
            ..PLAIN
        },
        Act {
            name: "project.save_as",
            input: |_, scene| json!({ "path": scene.out("copy.fcreator") }),
            moves_to: Some("copy.fcreator"),
            ..PLAIN
        },
        Act {
            name: "project.open",
            input: |_, scene| json!({ "path": scene.out("film.fcreator") }),
            moves_to: Some("film.fcreator"),
            ..PLAIN
        },
        Act {
            name: "project.new",
            // У нового проекта файла нет: чтобы сверить и его, его тут же записывают.
            then: |speaker, scene| {
                let place = json!({ "path": scene.out("new.fcreator") });
                does(speaker, "project.save_as", place);
            },
            moves_to: Some("new.fcreator"),
            ..PLAIN
        },
    ]
}
