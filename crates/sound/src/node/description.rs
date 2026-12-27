//! Чтение `node.toml`.
//!
//! Описание пишет кто угодно, в том числе агент, поэтому всё непонятное — отказ с местом и причиной, а не
//! догадка: опечатка в имени поля иначе тихо превратилась бы в заводское значение.
use super::{
    Extent, Inner, InputPort, Length, Memory, MemoryShape, NodeError, NodeFiles, NodeKind,
    OnSilence, Over, Place, Problem, RingLength, events,
    fields::{
        ExtentField, KindField, LengthField, MemoryFields, NodeFields, OverField, SilenceField,
    },
    greatest_signal,
};
use crate::{reference::KernelKind, shader::words};
use property::{
    Id, Knob, KnobKind, Unit,
    description::{
        KnobRules, ListError, MAX_ABOUT, MAX_NAME, Problem as KnobProblem, check_text, expected,
        id_of, line_of,
    },
};
use std::{collections::HashSet, ops::RangeInclusive};
use toml::Spanned;

/// Версия формата описания, которую понимает эта программа.
pub const FORMAT_VERSION: u32 = 1;

// Пределы берегут видеопамять и видеокарту того, кто возьмёт чужой узел. Это не настройки вкуса: внутри
// них автор решает сам.
const MAX_BYTES: usize = 256 * 1024;
const MAX_INPUTS: usize = 8;
const MAX_MEMORIES: usize = 4;
const MAX_CELLS: u32 = 4096;
const MAX_HISTORY: u32 = 4096;
/// Линий рядом бывает не больше: столько хватает самой густой реверберации.
const MAX_LANES: u32 = 32;
/// Две минуты стерео на 48 кГц — 46 МБ.
const MAX_SECONDS: f64 = 120.0;
/// Каналов больше у звуковых карт не бывает.
const MAX_CHANNELS: u16 = 64;

pub(super) type Outcome<T> = Result<T, NodeError>;

pub(super) fn read(files: NodeFiles, kernel: Option<KernelKind>) -> Outcome<Inner> {
    let text = &*files.description;
    let whole = |problem: Problem| NodeError::new(Place::File, problem);
    if text.len() > MAX_BYTES || files.shader.len() > MAX_BYTES {
        return Err(whole(KnobProblem::TooLong { most: MAX_BYTES }.into()));
    }
    let fields: NodeFields = toml::from_str(text).map_err(|error| {
        let line = error.span().map(|span| line_of(text, span.start));
        let place = line.map_or(Place::File, Place::Line);
        NodeError::new(place, KnobProblem::Syntax(error.message().to_owned()))
    })?;
    if fields.format_version != FORMAT_VERSION {
        return Err(whole(Problem::OtherFormat {
            found: fields.format_version,
            known: FORMAT_VERSION,
        }));
    }
    check_texts(&fields)?;
    let knobs = knobs(text, fields.knobs)?;
    let accumulated = accumulated(&fields.accumulate, &knobs)?;
    let hits = fields.hits.map(|hits| events::hit_port(hits, &knobs));
    let notes = fields
        .notes
        .map(|notes| events::note_port(text, notes, &knobs));
    let extent = |name, field: Option<ExtentField>| match field {
        Some(field) => extent(field, &knobs).map_err(|problem| at(name, problem)),
        None => Ok(Extent::NONE),
    };
    let over = match fields.over {
        OverField::Frames => Over::Frames,
        OverField::Channels => Over::Channels,
    };
    let kind = match fields.kind {
        KindField::Generator => NodeKind::Generator,
        KindField::Effect => NodeKind::Effect,
        KindField::Mixer => NodeKind::Mixer,
    };
    let node = Inner {
        id: id_of(&fields.id).map_err(|problem| at("id", problem))?,
        version: fields.version,
        kind,
        over,
        inputs: inputs(text, fields.inputs, kind)?,
        hits: hits.transpose()?,
        notes: notes.transpose()?,
        accumulated,
        memories: memories(text, fields.memories, over, &knobs)?,
        latency: extent("latency", fields.latency)?,
        lookahead: match fields.lookahead {
            Some(field) => Extent::Fixed(length(field).map_err(|p| at("lookahead", p))?),
            None => Extent::NONE,
        },
        warm_up: extent("warm_up", fields.warm_up)?,
        tail: extent("tail", fields.tail)?,
        on_silence: match fields.on_silence {
            SilenceField::Runs => OnSilence::Runs,
            SilenceField::Sleeps => OnSilence::Sleeps,
        },
        channels: span("channels", fields.channels, 1..=MAX_CHANNELS)?,
        rates: span("rates", fields.rates, 1..=u32::MAX)?,
        longest_block: match fields.longest_block {
            Some(0) => return Err(at("longest_block", expected("longest_block", "1 or more"))),
            Some(frames) => frames,
            None => u32::MAX,
        },
        knobs,
        name: fields.name,
        about: fields.about,
        author: fields.author,
        license: fields.license,
        files: files.clone(),
        kernel,
    };
    check_names(&node)?;
    Ok(node)
}

pub(super) fn at(field: &'static str, problem: impl Into<Problem>) -> NodeError {
    NodeError::new(Place::Field(field), problem)
}

fn check_texts(fields: &NodeFields) -> Outcome<()> {
    check_text(&fields.name, MAX_NAME).map_err(|problem| at("name", problem))?;
    check_text(&fields.about, MAX_ABOUT).map_err(|problem| at("about", problem))?;
    for (name, text) in [("author", &fields.author), ("license", &fields.license)] {
        if let Some(text) = text {
            check_text(text, MAX_NAME).map_err(|problem| at(name, problem))?;
        }
    }
    if fields.version == 0 {
        return Err(at("version", expected("version", "1 or more")));
    }
    Ok(())
}

/// Ручки узла или свойства ноты: и те и другие доходят до шейдера одним числом.
pub(super) fn knobs(
    text: &str,
    fields: Vec<Spanned<property::description::KnobFields>>,
) -> Outcome<Vec<Knob>> {
    let rules = KnobRules {
        reserved: words::COMMON,
        may_follow_cut: false,
        is_for_shader: true,
    };
    let knobs = property::description::read(text, rules, fields).map_err(|error| match error {
        ListError::Knob(wrong) => NodeError::new(
            Place::Knob {
                id: wrong.id,
                line: wrong.line,
            },
            wrong.problem,
        ),
        ListError::Whole(problem) => at("knob", problem),
    })?;
    let is_number = |knob: &&Knob| {
        matches!(
            knob.kind(),
            KnobKind::Number(_) | KnobKind::Flag { .. } | KnobKind::Choice(_)
        )
    };
    match knobs.iter().find(|knob| !is_number(knob)) {
        Some(_) => Err(at("knob", Problem::KnobWithoutNumber)),
        None => Ok(knobs),
    }
}

/// Ручка-число с такой единицей.
fn number_knob(name: &str, knobs: &[Knob]) -> Result<(Id, Unit), Problem> {
    let mut knobs = knobs.iter();
    let known = knobs.find_map(|knob| match knob.kind() {
        KnobKind::Number(number) if knob.id().as_str() == name => Some((knob.id(), number.unit())),
        _ => None,
    });
    known.ok_or_else(|| Problem::UnknownKnob(name.to_owned()))
}

fn seconds_knob(name: &str, knobs: &[Knob]) -> Result<Id, Problem> {
    match number_knob(name, knobs)? {
        (id, Unit::Seconds) => Ok(id),
        _ => Err(expected("knob", "a knob with `unit = \"seconds\"`").into()),
    }
}

fn accumulated(names: &[String], knobs: &[Knob]) -> Outcome<Vec<Id>> {
    let known = names.iter().map(|name| {
        let (id, unit) = number_knob(name, knobs).map_err(|problem| at("accumulate", problem))?;
        if unit != Unit::Hertz {
            return Err(at("accumulate", Problem::NotAFrequency));
        }
        Ok(id)
    });
    known.collect()
}

const LENGTH: &str = "either `frames` or `seconds`, up to 120 seconds";

pub(super) fn length(field: LengthField) -> Result<Length, Problem> {
    let wrong = || Problem::from(expected("length", LENGTH));
    match (field.frames, field.seconds) {
        (Some(frames), None) => Ok(Length::Frames(frames)),
        (None, Some(seconds)) if (0.0..=MAX_SECONDS).contains(&seconds) => {
            Ok(Length::Seconds(seconds))
        }
        _ => Err(wrong()),
    }
}

pub(super) fn extent(field: ExtentField, knobs: &[Knob]) -> Result<Extent, Problem> {
    let first = match (
        field.frames,
        field.seconds,
        field.knob,
        field.repeats,
        field.fades,
    ) {
        (frames, seconds, None, None, None) => {
            length(LengthField { frames, seconds }).map(Extent::Fixed)?
        }
        (None, None, Some(knob), None, None) => Extent::Knob(seconds_knob(&knob, knobs)?),
        (None, None, None, Some(repeats), None) => Extent::Repeats {
            every: seconds_knob(&repeats.every, knobs)?,
            share: number_knob(&repeats.share, knobs)?.0,
        },
        (None, None, None, None, Some(knob)) => Extent::Fades(seconds_knob(&knob, knobs)?),
        _ => {
            let kinds = "one of `frames`, `seconds`, `knob`, `repeats` or `fades`";
            return Err(expected("length", kinds).into());
        }
    };
    match field.plus {
        None => Ok(first),
        Some(plus) => Ok(Extent::Sum(Box::new([first, extent(*plus, knobs)?]))),
    }
}

fn inputs(
    text: &str,
    fields: Vec<Spanned<super::fields::InputFields>>,
    kind: NodeKind,
) -> Outcome<Vec<InputPort>> {
    let fits = match kind {
        NodeKind::Generator => fields.is_empty(),
        NodeKind::Effect => !fields.is_empty(),
        NodeKind::Mixer => fields.len() >= 2,
    };
    if !fits {
        return Err(at("input", Problem::InputsDoNotFitKind));
    }
    if fields.len() > MAX_INPUTS {
        return Err(at("input", KnobProblem::TooMany { most: MAX_INPUTS }));
    }
    let ports = fields.into_iter().map(|spanned| {
        let place = Place::Line(line_of(text, spanned.span().start));
        let fields = spanned.into_inner();
        let id = id_of(&fields.id).map_err(|problem| NodeError::new(place.clone(), problem))?;
        if fields.history > MAX_HISTORY {
            let problem = expected("history", "up to 4096 frames");
            return Err(NodeError::new(place, problem));
        }
        Ok(InputPort {
            id,
            is_required: !fields.optional,
            history: fields.history,
        })
    });
    ports.collect()
}

fn memories(
    text: &str,
    fields: Vec<Spanned<MemoryFields>>,
    over: Over,
    knobs: &[Knob],
) -> Outcome<Vec<Memory>> {
    if fields.len() > MAX_MEMORIES {
        let problem = KnobProblem::TooMany { most: MAX_MEMORIES };
        return Err(at("memory", problem));
    }
    if !fields.is_empty() && over == Over::Frames {
        return Err(at("memory", Problem::MemoryOverFrames));
    }
    let memories = fields.into_iter().map(|spanned| {
        let line = line_of(text, spanned.span().start);
        memory(spanned.into_inner(), knobs)
            .map_err(|problem| NodeError::new(Place::Line(line), problem))
    });
    memories.collect()
}

fn memory(fields: MemoryFields, knobs: &[Knob]) -> Result<Memory, Problem> {
    let id = id_of(&fields.id)?;
    let shape = match (fields.frames, fields.seconds, fields.knob, fields.cells) {
        (None, None, None, Some(cells)) if (1..=MAX_CELLS).contains(&cells) => {
            MemoryShape::Cells(cells)
        }
        (None, None, Some(name), None) => {
            let knob = seconds_knob(&name, knobs)?;
            let mut all = knobs.iter();
            let most = all.find(|known| known.id() == knob).map(greatest_signal);
            if most.is_none_or(|most| f64::from(most) > MAX_SECONDS) {
                return Err(expected("knob", "a knob that never exceeds 120 seconds").into());
            }
            MemoryShape::Ring(RingLength::Knob(knob))
        }
        (frames, seconds, None, None) => {
            MemoryShape::Ring(RingLength::Fixed(length(LengthField { frames, seconds })?))
        }
        _ => {
            let shapes = "one of `frames`, `seconds`, `knob` or `cells` (up to 4096)";
            return Err(expected("memory", shapes).into());
        }
    };
    let lanes = fields.lanes.unwrap_or(1);
    let is_ring = matches!(shape, MemoryShape::Ring(_));
    if !(1..=MAX_LANES).contains(&lanes) || (lanes > 1 && !is_ring) {
        return Err(expected("lanes", "from 1 to 32, and only for a memory of past sound").into());
    }
    if ring_seconds(&shape, knobs) * f64::from(lanes) > MAX_SECONDS {
        return Err(expected("lanes", "so few that all of them hold up to 120 seconds").into());
    }
    Ok(Memory { id, shape, lanes })
}

/// Сколько секунд держит одна линия. Длина в отсчётах мала при любой частоте, и её не считают.
fn ring_seconds(shape: &MemoryShape, knobs: &[Knob]) -> f64 {
    match shape {
        MemoryShape::Ring(RingLength::Fixed(Length::Seconds(seconds))) => *seconds,
        MemoryShape::Ring(RingLength::Knob(knob)) => {
            let knob = knobs.iter().find(|known| known.id() == *knob);
            knob.map_or(0.0, |knob| f64::from(greatest_signal(knob)))
        }
        MemoryShape::Ring(RingLength::Fixed(Length::Frames(_))) | MemoryShape::Cells(_) => 0.0,
    }
}

fn span<T: PartialOrd + Copy>(
    name: &'static str,
    field: Option<[T; 2]>,
    whole: RangeInclusive<T>,
) -> Outcome<RangeInclusive<T>> {
    let Some([least, most]) = field else {
        return Ok(whole);
    };
    if least > most || !whole.contains(&least) || !whole.contains(&most) {
        return Err(at(
            name,
            expected(name, "the least and the most, in this order"),
        ));
    }
    Ok(least..=most)
}

/// Все имена, которые увидит шейдер, обязаны различаться.
fn check_names(node: &Inner) -> Outcome<()> {
    let mut known: HashSet<String> = words::COMMON.iter().map(|word| (*word).into()).collect();
    for word in words::of(&node.vocabulary()) {
        if !known.insert(word.clone()) {
            return Err(NodeError::new(Place::File, Problem::NameTaken(word)));
        }
    }
    Ok(())
}
