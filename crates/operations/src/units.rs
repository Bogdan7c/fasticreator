//! Части документа словами языка: о чём спорят, на что клиент смотрел и что там сейчас стоит.
//!
//! Часть зовётся путём внутри чтения объекта, как изменённые свойства в отчёте о правке: имя оттуда можно прислать обратно.
//! Меньше независимой части не бывает, поэтому «look.position_y» и «look.position_x» — одно и то же место.
use crate::{
    fault::Fault,
    language::hide_content,
    names::Names,
    reads::object_in,
    reasons,
    refusals::fault_of_place,
    report::{field_path, object_name, place_name, place_of, property_path},
    unborn::Unborn,
    wire::{
        Around,
        ids::document_object,
        time::{text_of, ticks_of},
    },
};
use document::model::{
    difference::{DocumentObject, Property},
    dispute::{Part, Unit as ModelUnit, named_parts},
    keyframe::StyleParameter,
    knowledge::Knowledge,
    project::{Project, compared_fields},
    time::Time,
};
use property::Id;
use protocol::{RefusalCode, Unit, VariantId};
use serde_json::{Map, Value};

/// Момент ключа пишут после этого знака.
const AT: char = '@';

/// Показывать ли тексты, названия и пути.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Shown,
    Hidden,
}

/// Имя части документа.
pub fn unit_name(unit: ModelUnit, variant: VariantId) -> Unit {
    let ModelUnit {
        object,
        place,
        part,
    } = unit;
    Unit {
        object: object_name(object),
        place: place_name(place, variant),
        part: match part {
            Part::Whole => None,
            Part::Named(name) => Some(field_path(object, name)),
            // Постоянные значения эффекта — одна часть на всех, а своя у ручки только кривая.
            Part::Knob(_, knob) if matches!(object, DocumentObject::Effect(_)) => {
                Some(property_path(object, Property::Keys(knob)))
            }
            Part::Knob(of, knob) => Some(property_path(object, constant(of, knob))),
            Part::Key(of, knob, at) => {
                let curve = property_path(object, keys(of, knob));
                Some(format!("{curve}{AT}{}", text_of(at.ticks())))
            }
        },
    }
}

const fn constant(of: &'static str, knob: Id) -> Property {
    if of.is_empty() {
        Property::Knob(knob)
    } else {
        Property::PartKnob(of, knob)
    }
}

const fn keys(of: &'static str, knob: Id) -> Property {
    if of.is_empty() {
        Property::Keys(knob)
    } else {
        Property::PartKeys(of, knob)
    }
}

/// Часть документа, которую назвал клиент. Объект ищут в `project` — в той версии, на которую он смотрел.
pub fn unit_of(unit: &Unit, project: &Project) -> Result<ModelUnit, Fault> {
    let place = place_of(&unit.place).map_err(|fault| fault.inside("place"))?;
    let (names, knowledge) = (Names::default(), Knowledge::default());
    let seen = project.seen_from(place, &knowledge);
    let seen = seen.map_err(|gone| fault_of_place(gone).inside("place"))?;
    let around = Around::new(&seen, &names, &knowledge);
    let object = document_object(&unit.object, &around);
    let object = object.map_err(|fault| fault.inside("object"))?;
    let part = match &unit.part {
        None => Part::Whole,
        Some(name) => part_of(object, name).ok_or_else(|| {
            let unknown = Fault::with_code(RefusalCode::Malformed, reasons::PART_UNKNOWN);
            let unknown = unknown.with("got", name.as_str()).inside("part");
            unknown.about(unit.object.clone())
        })?,
    };
    Ok(ModelUnit {
        object,
        place,
        part,
    })
}

fn part_of(object: DocumentObject, name: &str) -> Option<Part> {
    let of = |property| ModelUnit::of_property(object, Default::default(), property).part;
    let named = named_parts(object).into_iter();
    let mut named = named.filter(|part| field_path(object, part) == name);
    if let Some(part) = named.next() {
        return Some(Part::Named(part));
    }
    let word = object_name(object).kind().word();
    let fields = compared_fields().into_iter();
    let fields = fields.filter(|(kind, _)| *kind == word);
    let fields = fields.flat_map(|(_, fields)| fields.iter());
    let mut fields = fields.chain(found_by_comparing(object));
    if let Some(field) = fields.find(|field| field_path(object, field) == name) {
        return Some(of(Property::Field(field)));
    }
    if let Some((curve, at)) = name.split_once(AT) {
        let (Property::Keys(knob), of) = knob_of(object, curve)? else {
            return None;
        };
        let at = Time::from_ticks(ticks_of(at).ok()?);
        let key = Property::Key(of, knob, at);
        return Some(ModelUnit::of_property(object, Default::default(), key).part);
    }
    let (property, part) = knob_of(object, name)?;
    Some(of(match (property, part) {
        (own, "") => own,
        (Property::Knob(knob), part) => Property::PartKnob(part, knob),
        (Property::Keys(knob), part) => Property::PartKeys(part, knob),
        (own, _) => own,
    }))
}

/// Свойства, которые в структуре объекта не лежат полем: их называет сравнение снимков.
const fn found_by_comparing(object: DocumentObject) -> &'static [&'static str] {
    match object {
        DocumentObject::Clip(_) => &[
            "track",
            "montage",
            "content",
            "path",
            "separate_axes",
            "uniform_scale",
            "pins",
            "zones",
            "forces",
        ],
        DocumentObject::Effect(_) => &["kind"],
        _ => &[],
    }
}

/// Части клипа, у которых ручки свои: имена ручек у них повторяются.
const CLIP_PARTS: [&str; 7] = [
    "shape",
    "particles",
    "pins",
    "copies",
    "physics",
    "repaint",
    "outside",
];

/// Ручка по пути к ней и часть клипа, у которой она лежит. У своих ручек часть пустая.
fn knob_of(object: DocumentObject, name: &str) -> Option<(Property, &'static str)> {
    let knob = Id::new(name.rsplit('.').next()?)?;
    let is_clip = matches!(object, DocumentObject::Clip(_));
    let has_own = !is_clip
        || StyleParameter::ALL
            .iter()
            .any(|own| own.described().knob().id() == knob)
        || knob.as_str() == POSITION;
    let own = [Property::Knob(knob), Property::Keys(knob)];
    let mut own = own.into_iter().filter(|_| has_own);
    if let Some(property) = own.find(|own| property_path(object, *own) == name) {
        return Some((property, ""));
    }
    let mut parts = CLIP_PARTS.into_iter().filter(|_| is_clip);
    parts.find_map(|part| {
        let own = [
            (Property::PartKnob(part, knob), Property::Knob(knob)),
            (Property::PartKeys(part, knob), Property::Keys(knob)),
        ];
        let mut own = own.into_iter();
        let (_, property) = own.find(|(path, _)| property_path(object, *path) == name)?;
        Some((property, part))
    })
}

/// Чтение, которым объект отдают целиком.
const OBJECT: &str = "object.get";

/// Обе оси места сразу: так зовётся ручка, у которой один путь.
const POSITION: &str = "position";

/// Что стоит в этой части. `None` — такого объекта или такой части в этом документе нет.
///
/// Объект целиком — это всё его чтение. Часть, которую чтение показывает в нескольких местах, приходит таблицей «путь —
/// значение». `names` — номера, которых называть нельзя.
pub fn value_of_unit(
    project: &Project,
    unit: ModelUnit,
    content: Content,
    names: &Unborn,
) -> Option<Value> {
    let seen = project.seen_from(unit.place, &Knowledge::default()).ok()?;
    let mut whole = object_in(&seen, &object_name(unit.object))?;
    if content == Content::Hidden {
        hide_content(OBJECT, &mut whole);
    }
    names.answer(OBJECT, &mut whole);
    let paths = match unit.part {
        Part::Whole => return Some(whole),
        Part::Named(name) => paths_of_named(unit.object, name),
        Part::Knob(of, knob) => paths_of_knob(unit, of, knob),
        Part::Key(of, knob, at) => {
            let curve = property_path(unit.object, keys(of, knob));
            let keys = at_path(&whole, &curve)?.get("keys")?.as_array()?;
            let at = Value::String(text_of(at.ticks()));
            return keys.iter().find(|key| key.get("at") == Some(&at)).cloned();
        }
    };
    if let [path] = paths.as_slice() {
        return at_path(&whole, path).cloned();
    }
    let found = paths.into_iter().filter_map(|path| {
        let value = at_path(&whole, &path)?.clone();
        Some((path, value))
    });
    let found: Map<String, Value> = found.collect();
    (!found.is_empty()).then_some(Value::Object(found))
}

fn at_path<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let mut steps = path.split('.');
    steps.try_fold(value, |value, step| value.get(step))
}

/// Где в чтении видна часть со своим именем.
fn paths_of_named(object: DocumentObject, name: &str) -> Vec<String> {
    let several: &[&str] = match (object, name) {
        (DocumentObject::Clip(_), "place") => &[
            "track",
            "timeline",
            "source_start",
            "speed",
            "motion",
            "stream",
        ],
        (DocumentObject::Clip(_), "clock") => &["timeline", "source_start", "speed"],
        (DocumentObject::Clip(_), "text.letters") => &[
            "content.text.text",
            "content.text.design.parts",
            "content.text.design.words",
        ],
        (DocumentObject::Clip(_), "text.parts") => &["content.text.design.parts"],
        (DocumentObject::Clip(_), name) if name.starts_with("text.") => {
            &["content.text.design.style", "content.text.design.animation"]
        }
        (DocumentObject::Effect(_), "settings") => &["kind", "values"],
        _ => &[],
    };
    if several.is_empty() {
        return vec![field_path(object, name)];
    }
    several.iter().map(|path| (*path).to_owned()).collect()
}

/// Где видна ручка вместе с теми, без которых она не значит ничего.
fn paths_of_knob(unit: ModelUnit, of: &'static str, knob: Id) -> Vec<String> {
    let path = |property| property_path(unit.object, property);
    let is_look = matches!(unit.object, DocumentObject::Clip(_)) && of.is_empty();
    if !is_look {
        return vec![path(constant(of, knob)), path(keys(of, knob))];
    }
    let members = StyleParameter::ALL.into_iter();
    let members = members.map(|own| own.described().knob().id());
    let members = members.filter(|own| {
        let part = Property::Knob(*own);
        ModelUnit::of_property(unit.object, unit.place, part).part == unit.part
    });
    let mut paths: Vec<_> = members
        .flat_map(|own| [path(constant(of, own)), path(keys(of, own))])
        .collect();
    if knob.as_str() == POSITION {
        paths.push("path".to_owned());
    }
    paths
}
