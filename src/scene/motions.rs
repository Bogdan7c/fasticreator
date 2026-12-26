//! Появления, уходы и движения по именам с плиток раздела Animate.
use super::{
    handbook::line,
    steps::{Options, StepEdge},
    values::{Refusal, Taking, easing, named},
};
use crate::model::motion::{
    Cycle, CycleKind, Edge, Edges, MotionKind, MoveOrder, MovePreset, Subject, TextUnit,
    TravelPreset,
};

const MOVE_OPTIONS: [&str; 12] = [
    "length", "by", "order", "overlap", "bounce", "ease", "x", "y", "scale", "rotation", "blur",
    "opacity",
];
const CYCLE_OPTIONS: [&str; 3] = ["strength", "period", "covered"];
const TRAVEL_OPTIONS: [&str; 5] = ["x", "y", "zoom", "turn", "covered"];

/// Чем движутся части. Подписи в окне во множественном числе, а сценарий говорит «по букве».
fn unit(name: &str) -> Result<TextUnit, Refusal> {
    match name {
        "letter" => Ok(TextUnit::Letter),
        "word" => Ok(TextUnit::Word),
        "line" => Ok(TextUnit::Line),
        "whole" => Ok(TextUnit::Whole),
        "part" => Ok(TextUnit::Part),
        _ => Err(format!(
            "`by` does not take \"{name}\", use letter, word, line, whole or part"
        )),
    }
}

pub(super) fn movement(
    edge: StepEdge,
    preset: &str,
    options: Options,
    subject: Subject,
) -> Result<MotionKind, Refusal> {
    let presets: Vec<_> = MovePreset::for_subject(subject).collect();
    let preset = named(&presets, MovePreset::label, preset, "motion")?;
    let mut movement = preset.movement(subject);
    let mut options = Taking::new(options);
    if let Some(length) = options.time("length")? {
        movement.duration = length;
    }
    if let Some(by) = options.word("by")? {
        movement.unit = unit(&by)?;
    }
    if let Some(order) = options.word("order")? {
        movement.order = named(&MoveOrder::OF_COPIES, MoveOrder::label, &order, "order")?;
    }
    if let Some(overlap) = options.number("overlap")? {
        movement.overlap = overlap.clamp(0.0, 100.0);
    }
    if let Some(ease) = options.take("ease") {
        movement.easing = easing(&ease)?;
    }
    if let Some(bounce) = options.number("bounce")? {
        movement.set_bounce(bounce);
    }
    let pose = &mut movement.pose;
    let parts = [
        ("x", &mut pose.x),
        ("y", &mut pose.y),
        ("scale", &mut pose.scale),
        ("rotation", &mut pose.rotation),
        ("blur", &mut pose.blur),
        ("opacity", &mut pose.opacity),
    ];
    for (name, part) in parts {
        *part = options.number(name)?.unwrap_or(*part);
    }
    options.finish(&MOVE_OPTIONS)?;
    let edge = match edge {
        StepEdge::In => Edge::In,
        StepEdge::Out => Edge::Out,
    };
    Ok(MotionKind::Move { edge, movement })
}

/// Движение, пока клип на экране: повтор или медленный ход.
pub(super) fn during(
    name: &str,
    options: Options,
    subject: Subject,
) -> Result<MotionKind, Refusal> {
    let mut options = Taking::new(options);
    let covered = options.read("covered", "true or false", serde_json::Value::as_bool)?;
    let edges = covered.map(|covered| if covered { Edges::Covered } else { Edges::Bare });
    if let Ok(preset) = named(&TravelPreset::ALL, TravelPreset::label, name, "motion") {
        let mut travel = preset.travel(subject);
        for (name, part) in [
            ("x", &mut travel.x),
            ("y", &mut travel.y),
            ("zoom", &mut travel.zoom),
            ("turn", &mut travel.turn),
        ] {
            *part = options.number(name)?.unwrap_or(*part);
        }
        travel.edges = edges.unwrap_or(travel.edges);
        options.finish(&TRAVEL_OPTIONS)?;
        return Ok(MotionKind::Travel(travel));
    }
    let kind = named(&CycleKind::ALL, CycleKind::label, name, "motion")
        .map_err(|refusal| format!("{refusal}, or one of drift, grow, turn"))?;
    let mut cycle = Cycle::new(kind, subject);
    cycle.strength = options.number("strength")?.unwrap_or(cycle.strength);
    cycle.period = options.time("period")?.unwrap_or(cycle.period);
    cycle.edges = edges.unwrap_or(cycle.edges);
    options.finish(&CYCLE_OPTIONS)?;
    Ok(MotionKind::Cycle(cycle))
}

/// Имена движений и их ручек.
pub(super) fn handbook() -> String {
    let names = |names: Vec<&str>| {
        let names = names
            .iter()
            .map(|name| name.to_lowercase().replace(' ', "_"));
        names.collect::<Vec<_>>().join(" | ")
    };
    let presets = |subject| {
        MovePreset::for_subject(subject)
            .map(MovePreset::label)
            .collect()
    };
    let orders = MoveOrder::OF_COPIES.map(MoveOrder::label).to_vec();
    let mut text = String::from("\n## Motions\n");
    for (name, about) in [
        ("enter, leave of text", names(presets(Subject::Letters))),
        ("enter, leave of shapes", names(presets(Subject::Drawing))),
        ("enter, leave of files", names(presets(Subject::Picture))),
        ("length", "seconds for the whole motion".into()),
        ("by", "letter | word | line | whole for text, part for a graphic".into()),
        ("order", names(orders)),
        ("overlap", "percent: 0 moves the letters one by one, 100 all together".into()),
        ("bounce", "percent".into()),
        ("ease", "as in keys".into()),
        ("x, y", "where it comes from or goes to: percent of the font size for text, of the frame for the rest".into()),
        ("scale, rotation, blur, opacity", "how it looks there: percent, degrees, percent, percent".into()),
        ("during", names([
            CycleKind::ALL.map(CycleKind::label).as_slice(),
            TravelPreset::ALL.map(TravelPreset::label).as_slice(),
        ].concat())),
        ("strength, period", "for the repeating ones: percent, seconds".into()),
        ("x, y, zoom, turn", "for drift, grow and turn: percent or degrees per second".into()),
        ("covered", "true enlarges a picture a little, so that its edge never shows".into()),
    ] {
        line(&mut text, name, &about);
    }
    text
}
