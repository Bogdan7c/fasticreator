//! Через сколько слышна правка: от приказа до первого отсчёта, который карта взяла уже другим.
//!
//! На подставной карте это видно прямо: она помнит, что и когда ей дали. Настоящая отсчётов не показывает, и там время выводят из запаса:
//! пока карта не доиграет то, что уже сведено, правки не слышно.
use crate::{
    keys::Speakers,
    play::{Stage, wait_for_sound},
    rows::Row,
    spread::{Spread, milliseconds},
};
use engine::sound_graphs::SoundChoices;
use media_engine::{
    audio::{SoundWorkshop, TrackGraph},
    playback::{Player, SOUND_STOCK},
    test_support::{audio_clip, media, timeline},
    timeline::{AudioEffect, MasterOutput, Timeline},
};
use sound::{Graph, Id, Link, NodeKey, Origin, Passage, Score};
use std::{
    thread,
    time::{Duration, Instant},
};

/// Что правят.
#[derive(Clone, Copy)]
enum Edit {
    /// Громкость общего выхода: её меняет микшер.
    Volume,
    /// Ручку узла графа: у него блоки уже отправлены вперёд.
    Knob,
}

/// Столько правок подряд: одна могла попасть на удачный миг.
const EDITS: u32 = 8;
/// Между правками ручка доезжает до места, а запас снова полон.
const PAUSE: Duration = Duration::from_millis(600);
/// Правка тише этого — ещё не правка, а шум вычислений.
const HEARD: f32 = 1e-3;
/// Ровный звук: любая перемена видна в первом же отсчёте.
const LEVEL: f32 = 0.2;
const LENGTH: f64 = 120.0;

/// Устройство запаса: он целиком, кусок, который уже сводят, досыпка раз в 10 мс и вызов карты. Ручка графа ждёт ещё блоки, отправленные
/// вперёд.
const MOST: Duration = Duration::from_millis(350);
const WHY: &str = "предложен: запас 300 мс, а сверх него кусок, досыпка и блоки графа";

pub fn rows(stage: &Stage<'_>, choices: SoundChoices) -> Vec<Row> {
    let mut rows = vec![
        row(
            stage,
            choices,
            Edit::Volume,
            ("edit_volume", "громкость: от правки до выдачи карте"),
        ),
        row(
            stage,
            choices,
            Edit::Knob,
            ("edit_knob", "ручка узла графа: от правки до выдачи карте"),
        ),
    ];
    rows.push(Row::unknown(
        "server_latency",
        "буферы сервера звука",
        "PipeWire держит и своё, а карта называет только то, что знает сама",
    ));
    rows
}

fn row(
    stage: &Stage<'_>,
    choices: SoundChoices,
    edit: Edit,
    (key, what): (&'static str, &str),
) -> Row {
    let montage = |step| montage(stage, choices, edit, step);
    let told = match stage.speakers {
        Speakers::Stand => on_the_stand(stage, montage),
        Speakers::System => by_the_stock(stage, montage),
    };
    let (delays, latency) = match told {
        Ok(told) => told,
        Err(why) => return Row::unknown(key, what, why),
    };
    let Some(spread) = Spread::of(delays) else {
        return Row::unknown(key, what, "правки не услышали");
    };
    let row = match stage.speakers {
        Speakers::Stand => Row::measured(key, what, spread.worst(), "мс"),
        Speakers::System => Row::derived(key, what, spread.worst(), "мс"),
    };
    row.spread(&spread)
        .at_most(milliseconds(MOST), WHY)
        .noted(format!(
            "и ещё {} мс до динамика, по словам карты",
            milliseconds(latency)
        ))
}

/// Ровный звук. Чётный и нечётный шаг отличаются только тем, что правят.
fn montage(
    stage: &Stage<'_>,
    choices: SoundChoices,
    edit: Edit,
    step: u32,
) -> Result<Timeline, String> {
    let steady = media(
        "sound-proof-steady.wav",
        &format!("-f lavfi -i aevalsrc={LEVEL}|{LEVEL}:s=48000:d={LENGTH} -c:a pcm_f32le"),
    );
    let share = if step.is_multiple_of(2) { 1.0 } else { 0.5 };
    let mut montage = timeline(Vec::new());
    montage.duration = media_engine::time::MediaTime::from_secs_f64(LENGTH);
    let mut clip = audio_clip(1, steady, 0.0, LENGTH, 0.0);
    match edit {
        Edit::Volume => {
            montage.master = MasterOutput {
                gain: share,
                ..montage.master
            };
        }
        Edit::Knob => clip.effects = vec![AudioEffect::Graph(gain(stage, choices, share)?)].into(),
    }
    montage.audio_clips = vec![clip];
    Ok(montage)
}

/// Один узел: усиление входа.
fn gain(stage: &Stage<'_>, choices: SoundChoices, share: f32) -> Result<TrackGraph, String> {
    const KEY: NodeKey = NodeKey(1);
    let named = |name| Id::new(name).ok_or_else(|| format!("имя «{name}» не годится"));
    let node = sound::built_in_node(named("gain")?).ok_or("узла усиления нет")?;
    let graph = Graph {
        nodes: vec![(KEY, node.clone())],
        links: vec![Link {
            from: Origin::Entry,
            to: KEY,
            port: named("input")?,
            passage: Passage::Instant,
        }],
        exit: KEY,
    };
    let workshop = SoundWorkshop::on_card(stage.gpu.clone(), choices.graph);
    let prepared = workshop
        .prepare(&graph)
        .map_err(|error| error.to_string())?;
    // Громкость узла в процентах.
    let score = Score::default().with_knob(KEY, named("level")?, share * 100.0);
    TrackGraph::new(prepared, score).map_err(|error| format!("{error:?}"))
}

type Told = Result<(Vec<Duration>, Duration), String>;

fn on_the_stand(stage: &Stage<'_>, montage: impl Fn(u32) -> Result<Timeline, String>) -> Told {
    let card = &stage.stand;
    let player = stage.player(montage(0)?)?;
    start(&player)?;
    let mut delays = Vec::new();
    for step in 1..=EDITS {
        let next = montage(step)?;
        let before = card.played().last().copied().unwrap_or(0.0);
        let ordered = Instant::now();
        stage.show(&player, next);
        thread::sleep(PAUSE);
        let calls = card.calls_since(ordered);
        let changed = calls.iter().find(|call| {
            let mut samples = call.left.iter();
            samples.any(|sample| (sample - before).abs() > HEARD)
        });
        let changed = changed.ok_or("правку так и не услышали")?;
        delays.push(changed.at.duration_since(ordered));
    }
    Ok((
        delays,
        player.card_report().named_latency.unwrap_or_default(),
    ))
}

fn by_the_stock(stage: &Stage<'_>, montage: impl Fn(u32) -> Result<Timeline, String>) -> Told {
    let player = stage.player(montage(0)?)?;
    start(&player)?;
    let mut delays = Vec::new();
    for step in 1..=EDITS {
        let next = montage(step)?;
        let report = player.card_report();
        stage.show(&player, next);
        let rate = report.run.ok_or("карта потеряла запуск")?.sample_rate;
        let waiting = report.hauled.into_stock - report.hauled.into_card;
        delays.push(Duration::from_secs_f64(waiting as f64 / f64::from(rate)));
        thread::sleep(PAUSE);
    }
    Ok((
        delays,
        player.card_report().named_latency.unwrap_or_default(),
    ))
}

fn start(player: &Player) -> Result<(), String> {
    player.play(1.0);
    wait_for_sound(player, Instant::now())?;
    // Запас наполняется до конца.
    thread::sleep(SOUND_STOCK * 2);
    Ok(())
}
