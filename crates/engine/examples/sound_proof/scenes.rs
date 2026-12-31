//! Сцены замера. Собирают их теми же командами, какими проект пишет человек или чужая программа, а чужой проект открывают из файла.
use crate::{
    keys::{ExportBeside, Keys, SceneName},
    neighbours::{Neighbour, Order},
    toil::Toil,
};
use document::{
    model::{
        project::Project,
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    project_file,
};
use engine::{
    export::{ExportAudio, ExportFormat, ExportQuality, ExportRequest, HelperProcess},
    shelves::{FootageLooks, Shelves},
    sound_graphs::SoundChoices,
    test_support::{Film, TempDir, film, written},
};
use gpu::Lane;
use media_engine::{
    Gpu,
    export::{IfTaken, Publishing},
    films::FilmStyle,
    reshape::SpareSpace,
    test_support::{audio_clip, media, timeline},
    time::MediaTime,
    timeline::{PixelSize, Timeline, VoiceCleaning, VoiceFile, VoiceShelf},
};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc, time::Duration};

/// Нарочно ли звуку мешают. От этого зависит, что считать бедой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressure {
    /// Опоздавший блок — уже беда.
    Usual,
    /// Видеокарту и поток звука занимают сверх меры: блоки обязаны опаздывать, а тишины не должно быть и тогда.
    Deliberate,
}

/// Потоку звука не дают работать: система отняла процессор.
#[derive(Clone, Copy, Debug)]
pub struct Hold {
    pub every: Duration,
    pub during: Duration,
}

pub struct Scene {
    pub film: Film,
    pub from: MediaTime,
    pub neighbours: Vec<Neighbour>,
    pub hold: Option<Hold>,
    pub pressure: Pressure,
}

/// Кадров в секунду у собранных здесь сцен: чаще люди не монтируют.
const FRAMES_PER_SECOND: u32 = 60;
/// Столько длится сгенерированное видео: клипы его повторяют.
const FILM_SECONDS: u32 = 4;
/// Сцена длиннее замера: конец монтажа — не то, что меряют.
const SPARE_SECONDS: u32 = 8;
/// Такая остановка съедает две трети запаса, а не весь.
const STARVING: Hold = Hold {
    every: Duration::from_secs(1),
    during: Duration::from_millis(200),
};

pub fn choices(keys: &Keys) -> SoundChoices {
    let mut choices = SoundChoices::default();
    let live = &mut choices.graph.live;
    live.block_frames = keys.block.unwrap_or(live.block_frames);
    live.blocks_ahead = keys.ahead.unwrap_or(live.blocks_ahead);
    choices
}

/// Готовит сцену. `folder` — для всего, что она пишет по дороге.
pub fn scene(name: SceneName, keys: &Keys, gpu: &Gpu, folder: &TempDir) -> Result<Scene, String> {
    let length = keys.from.as_secs() as u32 + keys.length.as_secs() as u32 + SPARE_SECONDS;
    let project = match name {
        SceneName::Silence => written(silence(keys.size, length)),
        SceneName::Usual => written(usual(keys.size, length)),
        SceneName::Heavy | SceneName::Starving => written(joined([
            silence(keys.size, length),
            instruments(keys.tracks, length),
        ])),
        SceneName::Together => written(joined([
            usual(keys.size, length),
            instruments(keys.tracks, length),
            pile(0, length),
        ])),
        SceneName::Project => opened(keys.project.as_deref())?,
    };
    // Чужому проекту нужны его готовые маски и пути камеры, а своим сценам хватает временной папки.
    let shelves = match name {
        SceneName::Project => Shelves::of_system(FootageLooks::usual()),
        _ => Shelves::within(folder.path()),
    };
    let mut neighbours = match name {
        SceneName::Silence | SceneName::Usual | SceneName::Heavy | SceneName::Project => Vec::new(),
        SceneName::Together => vec![
            Neighbour::Physics(|number| written(pile(number, 6))),
            Neighbour::Network(Box::new(noisy_voice())),
        ],
        SceneName::Starving => vec![
            Neighbour::Toil(Toil {
                lane: Lane::Picture,
                work: Duration::from_millis(14),
                every: Some(Duration::from_secs(1) / FRAMES_PER_SECOND),
            }),
            Neighbour::Toil(Toil {
                lane: Lane::Background,
                work: Duration::from_millis(350),
                every: None,
            }),
        ],
    };
    let is_with_picture = matches!(name, SceneName::Together | SceneName::Project);
    if keys.export == ExportBeside::Yes && is_with_picture {
        neighbours.push(Neighbour::Export(Box::new(order(&project, folder)?)));
    }
    let is_starving = name == SceneName::Starving;
    Ok(Scene {
        film: film(gpu, project, shelves, choices(keys))?,
        from: MediaTime::from_secs_f64(keys.from.as_secs_f64()),
        neighbours,
        hold: is_starving.then_some(STARVING),
        pressure: if is_starving {
            Pressure::Deliberate
        } else {
            Pressure::Usual
        },
    })
}

fn opened(path: Option<&Path>) -> Result<Project, String> {
    let path = path.ok_or("проект не назван")?;
    let told = |error: &dyn std::fmt::Debug| format!("{} не открылся: {error:?}", path.display());
    let bytes = std::fs::read(path).map_err(|error| told(&error))?;
    project_file::decode(&bytes).map_err(|error| told(&error))
}

fn joined<const PARTS: usize>(parts: [Value; PARTS]) -> Value {
    let commands = parts.into_iter().flat_map(|part| match part {
        Value::Array(commands) => commands,
        single => vec![single],
    });
    Value::Array(commands.collect())
}

fn seconds(seconds: u32) -> String {
    format!("{seconds}s")
}

fn canvas(size: PixelSize) -> Value {
    json!({"op": "project.set", "input": {"settings": {
        "frame_size": {"width": size.width, "height": size.height},
        "frame_rate": FRAMES_PER_SECOND.to_string()}}})
}

/// Картинка есть, а звука нет ни у кого: поток звука сводит тишину.
fn silence(size: PixelSize, length: u32) -> Value {
    json!([
        canvas(size),
        {"op": "clip.connect", "input": {"new": {
            "name": "Фон",
            "content": {"shape": {"kind": "rectangle", "values": {"width": 400, "height": 300}}},
            "timeline": {"start": "0s", "end": seconds(length)}}}},
    ])
}

/// Видео встык, под ним его шум, музыка и голос с обработкой: то, что звучит в обычном ролике.
fn usual(size: PixelSize, length: u32) -> Value {
    let PixelSize { width, height } = size;
    let film = media(
        &format!("sound-proof-{width}x{height}.mp4"),
        &format!(
            "-f lavfi -i testsrc2=s={width}x{height}:r={FRAMES_PER_SECOND}:d={FILM_SECONDS} \
             -f lavfi -i sine=f=220:r=48000:d={FILM_SECONDS} -c:v libx264 -preset ultrafast -g 30 -pix_fmt yuv420p -c:a aac"
        ),
    );
    let mut commands = vec![
        canvas(size),
        json!({"op": "media.add", "as": "film", "input": {"file": {
            "name": "film.mp4", "path": film, "has_video": true, "has_audio": true, "duration": seconds(FILM_SECONDS),
            "frame_size": {"width": width, "height": height}, "frame_rate": FRAMES_PER_SECOND.to_string()}}}),
    ];
    let sounds = [
        ("music", "sine=f=330:r=48000:d=120", "low_pass"),
        ("voice", "sine=f=180:r=48000:d=120", "high_pass"),
    ];
    for (name, source, effect) in sounds {
        let path = media(
            &format!("sound-proof-{name}.wav"),
            &format!("-f lavfi -i {source} -ac 2 -c:a pcm_s16le"),
        );
        commands.extend([
            json!({"op": "media.add", "as": name, "input": {"file": {
                "name": name, "path": path, "has_audio": true, "duration": "120s"}}}),
            json!({"op": "clip.insert", "as": format!("{name}-clip"), "input": {"new": {
                "name": name, "content": {"media": {"media": {"$created": name}, "stream": "audio"}},
                "timeline": {"start": "0s", "end": seconds(length.min(120))}}, "place": {"new_track": "bottom"}}}),
            json!({"op": "effect.add", "input": {"clip": {"$created": format!("{name}-clip")},
                "kind": {"named": {"name": effect}}}}),
        ]);
    }
    for (number, start) in (0..length).step_by(FILM_SECONDS as usize).enumerate() {
        for stream in ["video", "audio"] {
            let name = format!("{stream}-{number}");
            let place = if number == 0 {
                json!({"new_track": "bottom"})
            } else {
                json!({"track": {"$created": format!("{stream}-0")}})
            };
            commands.push(json!({"op": "clip.insert", "as": name, "input": {"new": {
                "name": name, "content": {"media": {"media": {"$created": "film"}, "stream": stream}},
                "timeline": {"start": seconds(start), "end": seconds(start + FILM_SECONDS)}}, "place": place}}));
        }
    }
    Value::Array(commands)
}

/// Инструменты, у каждого своя дорожка, эхо и зал: графы, которые считает видеокарта.
fn instruments(tracks: usize, length: u32) -> Value {
    const SOUNDS: [&str; 3] = ["pad", "bass", "bell"];
    /// В темпе 120 в секунде две четверти.
    const QUARTERS: u32 = 2;
    let mut commands = vec![json!({"op": "music.set_tempo", "input": {"tempo": 120}})];
    for track in 0..tracks {
        let name = format!("instrument-{track}");
        let notes: Vec<Value> = (0..length * QUARTERS)
            .flat_map(|quarter| {
                [0, 4, 7].map(|step| {
                    json!({"from": format!("{quarter}q"), "to": format!("{}q", quarter + 1),
                        "pitch": 48 + step + track as u32 % 12, "strength": 0.4})
                })
            })
            .collect();
        commands.extend([
            json!({"op": "instrument.place", "as": name, "input": {"new": {
                "name": name, "sound": {"name": SOUNDS[track % SOUNDS.len()]},
                "timeline": {"start": "0s", "end": seconds(length)}, "plays": {"notes": {"notes": notes}}}}}),
            json!({"op": "effect.add", "input": {"clip": {"$created": name},
                "kind": {"named": {"name": "echo", "values": {"time": 0.2, "feedback": 40, "mix": 35}}}}}),
            json!({"op": "effect.add", "input": {"clip": {"$created": name}, "kind": {"named": {"name": "reverb"}}}}),
        ]);
    }
    Value::Array(commands)
}

/// Куча ящиков падает на пол, и на удары отвечает барабан. `number` делает каждую кучу новой: готовый расчёт ей не подойдёт.
fn pile(number: usize, length: u32) -> Value {
    const BOXES: usize = 12;
    let names: Vec<String> = (0..BOXES).map(|place| format!("box-{place}")).collect();
    let mut commands = Vec::new();
    for (place, name) in names.iter().enumerate() {
        commands.extend([
            json!({"op": "clip.connect", "as": name, "input": {"new": {
                "name": name, "content": {"shape": {"kind": "rectangle", "values": {"width": 80, "height": 80}}},
                "timeline": {"start": "0s", "end": seconds(length)},
                "look": {"position_x": place as i32 % 4 * 90 - 130, "position_y": -300 - place as i32 / 4 * 100}}}}),
            json!({"op": "physics.add", "input": {"clip": {"$created": name},
                "physics": {"values": {"acts": "solid", "bounce": number % 60}}}}),
        ]);
    }
    let bodies: Vec<Value> = names.iter().map(|name| json!({"$created": name})).collect();
    commands.push(json!({"op": "instrument.place", "input": {"new": {
        "name": "Удары", "sound": {"name": "drum"}, "timeline": {"start": "0s", "end": seconds(length)},
        "plays": {"hits": {"of": bodies}}}}}));
    Value::Array(commands)
}

/// Минута шума с тоном: столько сеть чистит за один раз.
fn noisy_voice() -> Timeline {
    let source = media(
        "sound-proof-noisy.wav",
        "-f lavfi -i anoisesrc=r=48000:a=0.1:d=60:s=7 -ac 2 -c:a pcm_s16le",
    );
    let mut voices = timeline(Vec::new());
    let mut clip = audio_clip(1, source.clone(), 0.0, 60.0, 0.0);
    clip.cleaning = Some(VoiceCleaning {
        voice: VoiceFile {
            source,
            channels: 2,
            // Настоящую папку на каждую минуту даёт сосед.
            shelf: VoiceShelf::new("".into()),
        },
        strength: 1.0,
    });
    voices.audio_clips = vec![clip];
    voices
}

fn order(project: &Project, folder: &TempDir) -> Result<Order, String> {
    /// Столько видео помощник пишет за раз: потом начинает заново.
    const LONGEST: Time = Time::from_ticks(10 * TICKS_PER_SECOND);
    let end = project.content_duration().min(LONGEST);
    let settings = project.settings();
    Ok(Order {
        project: project.clone(),
        request: ExportRequest {
            output: folder.path().join("beside.mp4"),
            publishing: Publishing {
                if_taken: IfTaken::Replace,
                folder: None,
            },
            range: TimeRange::new(Time::ZERO, end).map_err(|error| format!("{error:?}"))?,
            frame_size: settings.frame_size(),
            frame_rate: settings.frame_rate(),
            format: ExportFormat::ALL[0],
            quality: ExportQuality::Standard,
            audio: ExportAudio::Include,
            spare: SpareSpace::default(),
            row: None,
            frame: None,
        },
        runner: Box::new(HelperProcess::new(Arc::new(|| {}))),
        prepared: FilmStyle::default(),
    })
}
