//! Перемена словами: «0.4 s earlier», «volume −6.0 → −9.0 dB», «removed».
//!
//! Имена, единицы и число знаков берутся из описаний ручек, поэтому панель зовёт ручку так же, как инспектор. У остальных
//! частей описания нет: их слова лежат в [`nouns`], и тест следит, чтобы ни одна часть документа не осталась без них. О чём
//! сказать нечего, сказано честное «changed»: имени поля из кода человек не видит.
//!
//! Ни документа, ни ядра здесь нет: на входе значения, какими их отдаёт сравнение, на выходе строка.
mod nouns;
mod values;

pub use values::{clock, lowered, quote, raised};

use crate::model::dispute::Part;
use nouns::noun;
use property::{Id, Knob};
use serde_json::{Map, Value};
use values::{
    fraction, moment, seconds, shift, short, short_value, shown, span, suffix_of_knob,
    suffix_of_named,
};

/// О какой части речь и как зовут ручки её объекта.
#[derive(Clone, Copy)]
pub struct Subject<'a> {
    pub part: Part,
    pub knobs: &'a dyn Fn(Id) -> Option<&'a Knob>,
}

/// Из-за чего ветки не сошлись.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clash {
    /// Обе поменяли одно и то же.
    SameThing,
    /// Поменяли разное, но вместе это нарушило бы правило документа.
    DoNotFit,
}

/// Спор словами. Пустое значение стороны — сказать о ней коротко нечего: кнопка обойдётся без него.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisputeWords {
    pub was: String,
    pub mine: String,
    pub theirs: String,
}

const CHANGED: &str = "changed";
/// Разницу мельче этой не видно ни на таймлайне, ни в подписи.
const LEAST_SECONDS: f64 = 0.005;

/// Что стало с частью: было `was`, стало `now`. `None` — её тогда или теперь нет.
pub fn change(subject: Subject<'_>, was: Option<&Value>, now: Option<&Value>) -> String {
    let said = match subject.part {
        Part::Whole => vec![whole(was, now).to_owned()],
        Part::Named("place" | "clock") => timing(was, now),
        Part::Named(name) => named(name, subject, was, now),
        Part::Knob(..) => knob_facts(subject, was, now),
        Part::Key(_, knob, at) => {
            let at = seconds(at.as_secs_f64());
            vec![key((subject.knobs)(knob), &at, was, now)]
        }
    };
    if said.is_empty() {
        return CHANGED.to_owned();
    }
    said.join(", ")
}

/// Как зовут часть в перечне: «opacity», «text». `None` — это объект целиком.
pub fn part_name(subject: Subject<'_>) -> Option<String> {
    let of_knob = |knob| (subject.knobs)(knob).map(|knob| lowered(knob.name()));
    match subject.part {
        Part::Whole => None,
        Part::Named(name) => noun(name).map(str::to_owned),
        Part::Knob(_, knob) | Part::Key(_, knob, _) => of_knob(knob),
    }
}

/// То, о чём ветки не сошлись.
pub fn dispute(
    subject: Subject<'_>,
    base: Option<&Value>,
    [ours, theirs]: [Option<&Value>; 2],
    clash: Clash,
) -> DisputeWords {
    let common = |said: &str| format!("{said} in the common version");
    if clash == Clash::DoNotFit {
        return DisputeWords {
            was: "Each one is fine alone, but they do not fit together".to_owned(),
            mine: String::new(),
            theirs: String::new(),
        };
    }
    let sides = |was: String| DisputeWords {
        was,
        mine: change(subject, base, ours),
        theirs: change(subject, base, theirs),
    };
    match subject.part {
        Part::Whole => sides(common(if base.is_some() {
            "It was there"
        } else {
            "It was not there"
        })),
        Part::Named("place" | "clock") => {
            let stood = base.and_then(span);
            sides(match stood {
                Some((start, end)) => {
                    common(&format!("It stood at {} – {}", clock(start), clock(end)))
                }
                None => common("It stood elsewhere"),
            })
        }
        Part::Named("text.letters") => {
            let quoted = |value| text_of(value).map(|text| quote(&text)).unwrap_or_default();
            DisputeWords {
                was: common(&format!("The text was {}", quoted(base))),
                mine: quoted(ours),
                theirs: quoted(theirs),
            }
        }
        _ => {
            let facts = standing(subject, base, [ours, theirs]);
            if facts.is_empty() {
                let name = part_name(subject).unwrap_or_else(|| "It".to_owned());
                return DisputeWords {
                    was: format!("{} changed in both", raised(&name)),
                    mine: String::new(),
                    theirs: String::new(),
                };
            }
            // Одну ручку подписывают один раз, а у двух имя нужно каждой.
            let is_alone = facts.len() == 1;
            let side = |pick: fn(&Standing) -> &String| {
                let told = facts.iter().map(|own| {
                    if is_alone {
                        pick(own).clone()
                    } else {
                        format!("{} {}", own.name, pick(own))
                    }
                });
                told.collect::<Vec<_>>().join(", ")
            };
            let was = facts
                .iter()
                .map(|own| format!("{} was {}", own.name, own.was));
            DisputeWords {
                was: common(&raised(&was.collect::<Vec<_>>().join(", "))),
                mine: side(|own| &own.mine),
                theirs: side(|own| &own.theirs),
            }
        }
    }
}

/// Что стало с объектом целиком.
const fn whole(was: Option<&Value>, now: Option<&Value>) -> &'static str {
    match (was, now) {
        (None, Some(_)) => "added",
        (Some(_), None) => "removed",
        _ => CHANGED,
    }
}

/// Перемена одной ручки словами.
fn fact(knob: Option<&Knob>, was: Option<&Value>, now: Option<&Value>) -> String {
    let Some(knob) = knob else {
        return CHANGED.to_owned();
    };
    let name = lowered(knob.name());
    let of = |value: Option<&Value>| shown(knob, value?);
    match of(was).zip(of(now)) {
        Some((was, now)) if was != now => {
            format!("{name} {was} → {now}{}", suffix_of_knob(knob))
        }
        // Кривую, градиент и форму в строку не уложить, а совсем мелкой разницы в числе не видно.
        _ => format!("{name} {CHANGED}"),
    }
}

/// Ручка, это её постоянное значение или движение, и что там стоит.
type Entry = (Id, IsMoving, Value);

/// Записи ручек: у пары и у прозрачности они приходят таблицей «путь — значение», у остальных — как есть.
fn entries(subject: Subject<'_>, value: Option<&Value>) -> Vec<Entry> {
    let Some(value) = value else {
        return Vec::new();
    };
    let table = value
        .as_object()
        .filter(|table| table.keys().any(|path| path.contains('.')));
    let Some(table) = table else {
        let (Part::Knob(_, knob) | Part::Key(_, knob, _)) = subject.part else {
            return Vec::new();
        };
        return vec![(knob, IsMoving::No, value.clone())];
    };
    let entries = table.iter().filter_map(|(path, value)| {
        let mut steps = path.rsplit('.');
        let knob = Id::new(steps.next()?)?;
        let moving = steps.next() == Some("animation");
        let moving = if moving { IsMoving::Yes } else { IsMoving::No };
        Some((knob, moving, value.clone()))
    });
    entries.collect()
}

/// Это постоянное значение или ключи с ведущим.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IsMoving {
    Yes,
    No,
}

fn knob_facts(subject: Subject<'_>, was: Option<&Value>, now: Option<&Value>) -> Vec<String> {
    let (was, now) = (entries(subject, was), entries(subject, now));
    let find = |list: &[Entry], knob, moving| {
        let mut list = list.iter();
        let found = list.find(|(own, is_moving, _)| (*own, *is_moving) == (knob, moving));
        found.map(|(.., value)| value.clone())
    };
    let mut known = Vec::new();
    for (knob, moving, _) in now.iter().chain(&was) {
        if !known.contains(&(*knob, *moving)) {
            known.push((*knob, *moving));
        }
    }
    let facts = known.into_iter().filter_map(|(id, moving)| {
        let (before, after) = (find(&was, id, moving), find(&now, id, moving));
        if before == after {
            return None;
        }
        let knob = (subject.knobs)(id);
        let (before, after) = (before.as_ref(), after.as_ref());
        let named = knob.filter(|_| moving == IsMoving::Yes);
        Some(match named {
            Some(knob) => {
                let name = lowered(knob.name());
                format!("{name} animation {}", whole(before, after))
            }
            None => fact(knob, before, after),
        })
    });
    facts.collect()
}

/// Ключ ручки. Значение лежит внутри него.
fn key(knob: Option<&Knob>, at: &str, was: Option<&Value>, now: Option<&Value>) -> String {
    let name = knob.map(|knob| lowered(knob.name())).unwrap_or_default();
    if was.is_none() || now.is_none() {
        let said = format!("{name} keyframe at {at} {}", whole(was, now));
        return said.trim_start().to_owned();
    }
    let inside = |key: Option<&Value>| key?.get("value").cloned();
    let told = fact(knob, inside(was).as_ref(), inside(now).as_ref());
    format!("at {at}: {told}")
}

/// Где клип стоит и как идёт по материалу.
fn timing(was: Option<&Value>, now: Option<&Value>) -> Vec<String> {
    let (Some(was), Some(now)) = (was, now) else {
        return vec![whole(was, now).to_owned()];
    };
    let field = |name: &str| (was.get(name), now.get(name));
    let is_other = |name: &str| {
        let (was, now) = field(name);
        was != now
    };
    let mut said = Vec::new();
    let speeds = field("speed");
    let is_other_speed = speeds.0 != speeds.1;
    if let Some(((start, end), (new_start, new_end))) = span(was).zip(span(now)) {
        let (left, right) = (new_start - start, new_end - end);
        let is_seen = |shift: f64| shift.abs() >= LEAST_SECONDS;
        if is_seen(left) && !is_seen(left - right) {
            said.push(shift(left));
        } else {
            if is_seen(left) {
                said.push(format!("starts {}", shift(left)));
            }
            // Длину сменила скорость, и сказать надо о ней.
            if is_seen(right) && !is_other_speed {
                said.push(format!("ends {}", shift(right)));
            }
        }
    }
    if is_other("track") {
        said.push("on another track".to_owned());
    }
    if is_other_speed {
        let speed = |value: Option<&Value>| fraction(value?.get("speed")?.as_str()?);
        said.push(match (speed(speeds.0), speed(speeds.1)) {
            (Some(was), Some(now)) => format!("speed {}× → {}×", short(was), short(now)),
            _ => format!("speed {CHANGED}"),
        });
    }
    if is_other("motion") {
        said.push(match now.get("motion").and_then(Value::as_str) {
            Some("reverse") => "plays backwards".to_owned(),
            Some("hold") => "a still frame".to_owned(),
            _ => "plays forward".to_owned(),
        });
    }
    if said.is_empty() && is_other("source_start") {
        said.push("shows another part of the file".to_owned());
    }
    said
}

/// Части со своим именем.
fn named(
    name: &str,
    subject: Subject<'_>,
    was: Option<&Value>,
    now: Option<&Value>,
) -> Vec<String> {
    let turned = |yes: &str, no: &str| {
        let is_on = now.and_then(Value::as_bool).unwrap_or(false);
        vec![if is_on { yes } else { no }.to_owned()]
    };
    match name {
        "name" => return vec!["renamed".to_owned()],
        "enabled" => return turned("switched on", "switched off"),
        "visible" | "is_shown" => return turned("shown", "hidden"),
        "muted" => return turned("muted", "sound is on"),
        "locked" => return turned("locked", "unlocked"),
        "mix.solo" => return turned("solo", "solo is off"),
        "link" => {
            let is_linked = now.is_some();
            return vec![if is_linked { "linked" } else { "unlinked" }.to_owned()];
        }
        // Метка: место у неё одно.
        "at" => {
            let places = was.and_then(moment).zip(now.and_then(moment));
            return places
                .map(|(was, now)| shift(now - was))
                .into_iter()
                .collect();
        }
        "fades" => return fades(was, now),
        "text.letters" => {
            let texts = text_of(was)
                .zip(text_of(now))
                .filter(|(was, now)| was != now);
            return texts.map_or_else(
                || vec!["words changed".to_owned()],
                |(was, now)| vec![format!("{} → {}", quote(&was), quote(&now))],
            );
        }
        "settings" => return effect_settings(subject, was, now),
        _ => {}
    }
    if let Some(style) = name.strip_prefix("text.") {
        let told = text_style(style, subject, was, now);
        if !told.is_empty() {
            return told;
        }
    }
    let Some(noun) = noun(name) else {
        return Vec::new();
    };
    let sides = short_value(name, was).zip(short_value(name, now));
    if let Some((was, now)) = sides.filter(|(was, now)| was != now) {
        return vec![format!("{noun} {was} → {now}{}", suffix_of_named(name))];
    }
    // Чего не было, то появилось; пустой список — тоже «не было».
    let there = |value: Option<&'_ Value>| match value {
        Some(Value::Array(list)) => !list.is_empty(),
        Some(_) => true,
        None => false,
    };
    let verb = match (there(was), there(now)) {
        (false, true) => "added",
        (true, false) => "removed",
        _ => CHANGED,
    };
    vec![format!("{noun} {verb}")]
}

/// Проявление и исчезновение: названо только то, что поменялось.
fn fades(was: Option<&Value>, now: Option<&Value>) -> Vec<String> {
    let edges = [("fade_in", "fade in"), ("fade_out", "fade out")];
    let told = edges.into_iter().filter_map(|(field, name)| {
        let of = |value: Option<&Value>| moment(value?.get(field)?);
        let (was, now) = of(was).zip(of(now))?;
        let [was, now] = [was, now].map(short);
        (was != now).then(|| format!("{name} {was} → {now} s"))
    });
    told.collect()
}

/// Ручки эффекта хранятся одной частью: названы те, что разошлись.
fn effect_settings(subject: Subject<'_>, was: Option<&Value>, now: Option<&Value>) -> Vec<String> {
    let kind = |value: Option<&Value>| value.and_then(|own| own.get("kind").cloned());
    if kind(was) != kind(now) {
        return vec!["another version of the effect".to_owned()];
    }
    let told = differing(subject, values_of(was), values_of(now), |_| true);
    if told.is_empty() {
        return vec!["settings changed".to_owned()];
    }
    told
}

fn values_of(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value?.get("values")?.as_object()
}

fn differing(
    subject: Subject<'_>,
    was: Option<&Map<String, Value>>,
    now: Option<&Map<String, Value>>,
    fits: impl Fn(&str) -> bool,
) -> Vec<String> {
    let known = now.into_iter().flatten().filter(|(name, _)| fits(name));
    let told = known.filter_map(|(name, value)| {
        let before = was.and_then(|was| was.get(name));
        if before == Some(value) {
            return None;
        }
        let knob = (subject.knobs)(Id::new(name)?)?;
        Some(fact(Some(knob), before, Some(value)))
    });
    told.collect()
}

/// Оформление титра приходит целиком: из него берут то, о чём часть.
fn text_style(
    part: &str,
    subject: Subject<'_>,
    was: Option<&Value>,
    now: Option<&Value>,
) -> Vec<String> {
    const STYLE: &str = "content.text.design.style";
    let style = |value: Option<&'_ Value>| value.and_then(|own| own.get(STYLE).cloned());
    let (was, now) = (style(was), style(now));
    let (was, now) = (was.as_ref(), now.as_ref());
    let belongs = |knob: &str| {
        let rest = knob.strip_prefix(part);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
    };
    let mut told = Vec::new();
    let field = |value: Option<&Value>, name: &str| -> Option<Value> {
        let own = value?;
        own.get(name)
            .or_else(|| own.get("colors")?.get(name))
            .cloned()
    };
    let (before, after) = (field(was, part), field(now, part));
    if before != after {
        let noun = noun(&format!("text.{part}")).unwrap_or("look");
        let word = |value: &Option<Value>| {
            let text = value.as_ref()?.as_str()?;
            text.starts_with('#').then(|| text.to_owned())
        };
        told.push(match (word(&before), word(&after)) {
            (Some(was), Some(now)) => format!("{noun} {was} → {now}"),
            _ => format!("{noun} {CHANGED}"),
        });
    }
    told.extend(differing(subject, values_of(was), values_of(now), belongs));
    told
}

fn text_of(value: Option<&Value>) -> Option<String> {
    let text = value?.get("content.text.text")?;
    text.as_str().map(str::to_owned)
}

/// Значение одной ручки у обеих сторон и до них.
struct Standing {
    name: String,
    was: String,
    mine: String,
    theirs: String,
}

/// Ручки, которые разошлись хотя бы у одной стороны, если их значения говорятся коротко.
fn standing(
    subject: Subject<'_>,
    base: Option<&Value>,
    [ours, theirs]: [Option<&Value>; 2],
) -> Vec<Standing> {
    if let Part::Named(name) = subject.part {
        let told = |value| {
            let own = short_value(name, value)?;
            Some(format!("{own}{}", suffix_of_named(name)))
        };
        let all = told(base).zip(told(ours)).zip(told(theirs));
        let one = all
            .zip(noun(name))
            .map(|(((was, mine), theirs), noun)| Standing {
                name: noun.to_owned(),
                was,
                mine,
                theirs,
            });
        return one.into_iter().collect();
    }
    let sides = [base, ours, theirs].map(|value| entries(subject, value));
    let [was, mine, others] = &sides;
    let is_moving = |list: &[Entry]| {
        let mut list = list.iter();
        list.any(|(_, moving, _)| *moving == IsMoving::Yes)
    };
    if sides.iter().any(|side| is_moving(side)) {
        // Кривую в кнопку не уложить.
        return Vec::new();
    }
    let find = |list: &[Entry], knob: &Knob| {
        let mut list = list.iter();
        let (.., value) = list.find(|(own, ..)| *own == knob.id())?;
        Some(format!("{}{}", shown(knob, value)?, suffix_of_knob(knob)))
    };
    let told = was.iter().filter_map(|(id, ..)| {
        let knob = (subject.knobs)(*id)?;
        let own = Standing {
            name: lowered(knob.name()),
            was: find(was, knob)?,
            mine: find(mine, knob)?,
            theirs: find(others, knob)?,
        };
        let has_moved = own.was != own.mine || own.was != own.theirs;
        has_moved.then_some(own)
    });
    told.collect()
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
