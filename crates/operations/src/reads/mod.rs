//! Чтения: структура проекта словами языка, из любого места и версии.
//!
//! Имена полей те же, что во входе команд, а имена изменённых свойств в отчёте о правке — пути внутри этих ответов.
//! Поле с пометкой `x-content` несёт тексты, названия и пути: у кого права на них нет, тому его отрезают по
//! схеме, см. [`crate::schema`].
mod bounds;
mod catalogue;
mod clip;
mod knobs;
mod library;
mod music;
mod parts;
mod queries;
mod records;

pub use bounds::{BoundsView, ClipBounds};
pub use catalogue::KnobFamily;
pub(crate) use catalogue::catalogue as knob_families;
pub use clip::{ClipKind, ClipRow, ClipView};
pub(crate) use knobs::knobs_of;
pub use knobs::{EffectDescription, KnobDescription, KnobView, ValueSource};
pub use library::{
    FrameFormatView, GraphicView, LookView, MarkerView, MediaView, ProjectView, TableView,
    TrackView, TrackedObjectView, TransitionView,
};
pub use music::{
    InstrumentDescription, InstrumentView, MusicView, NoteView, PatternView, PlayedNoteView,
};
pub use parts::{EffectView, FolderView, MarkView, MaskView, MotionView};
pub use queries::{Query, QueryDescription};
pub use records::{FragmentRecord, TemplateRecord};

use crate::{
    fault::Fault,
    names::Names,
    printing::value_of,
    reading, reasons,
    refusals::fault_of_place,
    wire::{
        Around, Wire,
        effects::{EffectCode, LutTable, lut_print},
        graphics::OutsideValue,
        ids::Key,
        tracking::PathPoint,
    },
};
use document::model::{
    copies::ZoneNumber,
    creative::{EffectKind, Transition},
    ids::{
        ClipId, CompoundId, EffectId, InstrumentId, MarkerId, MediaId, NoteId,
        ObjectId as TrackedId, PatternId, TableId, TrackId, TransitionId,
    },
    knowledge::Knowledge,
    pins::PinNumber,
    project::{Clip, Place, Project, Track},
    simulation::ForceNumber,
    sound_nodes,
    time::Time,
};
use property::Id;
use protocol::{ObjectId, ObjectKind, Page, Refusal, RefusalCode};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use std::ops::Range;

/// Откуда читают: хранимый документ одной версии и место в нём.
#[derive(Clone, Copy)]
pub struct Shelf<'a> {
    pub document: &'a Project,
    pub knowledge: &'a Knowledge,
    pub place: Place,
}

/// Ответ на чтение. У списка `items` — массив, у чтения одной вещи — объект.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub items: Value,
    /// Откуда продолжать. `None` — это всё. Продолжают по той же версии документа, иначе страницы не сойдутся.
    pub next: Option<String>,
}

/// Страница, когда клиент её размера не назвал.
const USUAL_PAGE: usize = 200;
/// Больше за раз не отдаём, сколько бы ни просили: предел памяти ответа, а не настройка.
const LARGEST_PAGE: usize = 2000;

/// Строка таблицы.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TableRow {
    #[schemars(extend("x-content" = true))]
    pub cells: Vec<String>,
}

/// Вынесенная ручка в одной копии графики.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct OutsideKnobNow {
    pub knob: Key,
    #[schemars(extend("x-content" = true))]
    pub title: String,
    /// Что стоит внутри самой графики: к этому возвращает сброс.
    #[schemars(extend("x-content" = true))]
    pub home: OutsideValue,
    /// Своё у этой копии. Не названо — копия ручки не трогала.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    pub own: Option<OutsideValue>,
}

/// Объект целиком.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum ObjectView {
    Project(Box<ProjectView>),
    Media(Box<MediaView>),
    Track(Box<TrackView>),
    Clip(Box<ClipView>),
    Effect(Box<EffectView>),
    Folder(FolderView),
    /// Эффекты всех клипов, которые делят эту правку.
    Shared(Vec<EffectView>),
    Mask(Box<MaskView>),
    Motion(Box<MotionView>),
    Transition(Box<TransitionView>),
    Marker(MarkerView),
    Graphic(Box<GraphicView>),
    Look(LookView),
    Format(FrameFormatView),
    Table(Box<TableView>),
    TrackedObject(Box<TrackedObjectView>),
    /// Клипы, связанные между собой.
    Linked(Vec<ClipRow>),
    /// Булавка, зона копий или сила частиц.
    Mark(Box<MarkView>),
    Instrument(Box<InstrumentView>),
    Pattern(Box<PatternView>),
    Note(Box<NoteView>),
}

/// Читает документ.
pub fn answer(
    shelf: Shelf<'_>,
    query: &str,
    input: &Value,
    page: Option<&Page>,
) -> Result<Answer, Refusal> {
    let known = Query::LIST.iter().any(|known| known.name == query);
    if !known {
        let unknown = Fault::with_code(RefusalCode::UnknownOperation, reasons::READING_UNKNOWN);
        return Err(unknown.with("got", query).into());
    }
    let query: Query = reading::read_variant(query, input)?;
    let seen = shelf.document.seen_from(shelf.place, shelf.knowledge);
    let seen = seen.map_err(fault_of_place)?;
    Ok(query.run(&seen, shelf.knowledge, page)?)
}

/// Какая часть списка из `count` строк ложится на страницу и откуда продолжать. `None` — дальше ничего нет.
pub fn page_of(count: usize, page: Option<&Page>) -> Result<(Range<usize>, Option<String>), Fault> {
    let broken = || Fault::new(reasons::PAGE_BROKEN).inside("after");
    let start = match page.and_then(|page| page.after.as_deref()) {
        Some(after) => after.parse::<usize>().map_err(|_| broken())?,
        None => 0,
    };
    let most = page.map_or(USUAL_PAGE, |page| page.most as usize);
    let most = most.clamp(1, LARGEST_PAGE);
    if start > count {
        return Err(broken().with("count", count));
    }
    let end = (start + most).min(count);
    Ok((start..end, (end < count).then(|| end.to_string())))
}

/// Страница списка.
fn paged<T: Serialize>(items: Vec<T>, page: Option<&Page>) -> Result<Answer, Fault> {
    let (shown, next) = page_of(items.len(), page)?;
    Ok(Answer {
        items: value_of(&&items[shown]),
        next,
    })
}

fn one<T: Serialize>(item: &T) -> Answer {
    Answer {
        items: value_of(item),
        next: None,
    }
}

const fn missing(reason: &'static str) -> Fault {
    Fault::with_code(RefusalCode::NotFound, reason)
}

/// Причина «объекта такого вида с таким номером здесь нет».
pub(crate) const fn absence_of(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Clip => reasons::CLIP_NOT_FOUND,
        ObjectKind::Pin => reasons::PIN_NOT_FOUND,
        ObjectKind::Zone => reasons::ZONE_NOT_FOUND,
        ObjectKind::Force => reasons::FORCE_NOT_FOUND,
        ObjectKind::Track => reasons::TRACK_NOT_FOUND,
        ObjectKind::Media => reasons::MEDIA_NOT_FOUND,
        ObjectKind::Effect | ObjectKind::SharedEffect => reasons::EFFECT_NOT_FOUND,
        ObjectKind::EffectFolder => reasons::EFFECT_FOLDER_NOT_FOUND,
        ObjectKind::Mask => reasons::MASK_NOT_FOUND,
        ObjectKind::Motion => reasons::MOTION_NOT_FOUND,
        ObjectKind::Transition => reasons::TRANSITION_NOT_FOUND,
        ObjectKind::Marker => reasons::MARKER_NOT_FOUND,
        ObjectKind::Compound => reasons::COMPOUND_NOT_FOUND,
        ObjectKind::Look => reasons::LOOK_NOT_FOUND,
        ObjectKind::Format => reasons::FORMAT_NOT_FOUND,
        ObjectKind::Table => reasons::TABLE_NOT_FOUND,
        ObjectKind::TrackedObject => reasons::TRACKED_OBJECT_NOT_FOUND,
        ObjectKind::LinkGroup => reasons::LINK_NOT_FOUND,
        ObjectKind::Instrument => reasons::INSTRUMENT_NOT_FOUND,
        ObjectKind::Pattern => reasons::PATTERN_NOT_FOUND,
        ObjectKind::Note => reasons::NOTE_NOT_FOUND,
        // Проект есть всегда, а о новых видах язык ещё не знает.
        _ => reasons::OBJECT_WRONG_KIND,
    }
}

pub(crate) fn gone(object: &ObjectId) -> Fault {
    missing(absence_of(object.kind())).about(object.clone())
}

/// Клипы открытого монтажа вместе с дорожками.
fn placed(project: &Project) -> impl Iterator<Item = (&Track, &Clip)> {
    let tracks = project.tracks().iter();
    tracks.flat_map(|track| track.clips().iter().map(move |clip| (track, clip)))
}

fn clip_of(project: &Project, clip: ClipId) -> Result<&Clip, Fault> {
    let found = project.clip(clip);
    found.ok_or_else(|| gone(&ObjectId::Clip(clip.value())).inside("clip"))
}

impl Query {
    fn run(
        self,
        project: &Project,
        knowledge: &Knowledge,
        page: Option<&Page>,
    ) -> Result<Answer, Fault> {
        let names = Names::default();
        let around = Around::new(project, &names, knowledge);
        match self {
            Self::Project {} => Ok(one(&ProjectView::of(project))),
            Self::Object { object } => Ok(one(&object_view(project, &object)?)),
            Self::Media {} => paged(
                project.media_sources().iter().map(MediaView::of).collect(),
                page,
            ),
            Self::Tracks {} => {
                let tracks = project.tracks().iter();
                paged(
                    tracks.map(|track| TrackView::of(project, track)).collect(),
                    page,
                )
            }
            Self::Clips {
                track,
                kind,
                from,
                to,
            } => {
                let track: Option<TrackId> = field(track, &around, "track")?;
                let from: Option<Time> = field(from, &around, "from")?;
                let to: Option<Time> = field(to, &around, "to")?;
                let fits = |(own, clip): &(&Track, &Clip)| {
                    track.is_none_or(|track| own.id() == track)
                        && kind.is_none_or(|kind| ClipKind::of(clip.content()) == kind)
                        && from.is_none_or(|from| clip.end() > from)
                        && to.is_none_or(|to| clip.start() < to)
                };
                let rows = placed(project).filter(fits);
                let rows = rows.map(|(track, clip)| ClipRow::of(clip, track.id()));
                paged(rows.collect(), page)
            }
            Self::ClipKnobs { clip, at } => {
                let clip = clip_of(project, field(clip, &around, "clip")?)?;
                let at: Option<Time> = field(at, &around, "at")?;
                paged(knobs_of(clip, at.unwrap_or_else(|| clip.start())), page)
            }
            Self::ClipBounds { clips, at } => {
                let clips: Vec<ClipId> = field(clips, &around, "clips")?;
                let at: Time = field(at, &around, "at")?;
                Ok(one(&BoundsView::of(project, &clips, at, knowledge)))
            }
            Self::ClipFragment { clips } => {
                let clips: Vec<ClipId> = field(clips, &around, "clips")?;
                let record = FragmentRecord::of(project, &clips);
                Ok(one(&record.map_err(|fault| fault.inside("clips"))?))
            }
            Self::Template { clip } => {
                let clip: ClipId = field(clip, &around, "clip")?;
                let record = TemplateRecord::of(project, clip, knowledge);
                Ok(one(&record.map_err(|fault| fault.inside("clip"))?))
            }
            Self::ClipOutside { clip } => paged(
                outside_of(clip_of(project, field(clip, &around, "clip")?)?),
                page,
            ),
            Self::Effects { owner } => {
                let holds = [ObjectKind::Clip, ObjectKind::Track, ObjectKind::Media];
                if !holds.contains(&owner.kind()) {
                    let other = Fault::new(reasons::OBJECT_WRONG_KIND).about(owner);
                    return Err(other.inside("owner"));
                }
                let mut stacks = parts::stacks(project);
                let (_, stack) = stacks
                    .find(|(own, _)| *own == owner)
                    .ok_or_else(|| gone(&owner).inside("owner"))?;
                let effects = stack.instances().iter();
                let effects = effects.map(|effect| EffectView::of(effect, owner.clone()));
                paged(effects.collect(), page)
            }
            Self::EffectCode { effect } => {
                let code = effect_code(project, &effect);
                Ok(one(&code.map_err(|fault| fault.inside("effect"))?))
            }
            Self::Lut { print } => {
                let mut kinds = project.effect_kinds_everywhere();
                let table = kinds.find_map(|kind| match kind {
                    EffectKind::Lut(lut) if lut_print(lut.table()) == print => Some(lut.table()),
                    _ => None,
                });
                let unknown = || missing(reasons::LUT_UNKNOWN).inside("print");
                Ok(one(&LutTable::write(table.ok_or_else(unknown)?)))
            }
            Self::Masks { clip } => {
                let clip = clip_of(project, field(clip, &around, "clip")?)?;
                let masks = clip.all_masks();
                let masks = masks.map(|own| MaskView::of(project, clip, own));
                paged(masks.collect(), page)
            }
            Self::Transitions {} => {
                let transitions = project.transitions().iter();
                paged(transitions.map(TransitionView::of).collect(), page)
            }
            Self::Markers {} => paged(project.markers().iter().map(MarkerView::of).collect(), page),
            Self::Graphics {} => paged(
                project
                    .compounds()
                    .iter()
                    .map(|graphic| GraphicView::of(project, graphic))
                    .collect(),
                page,
            ),
            Self::Looks { graphic } => {
                let id: CompoundId = field(graphic, &around, "graphic")?;
                let graphic = project.compound(id);
                let graphic = graphic
                    .ok_or_else(|| gone(&ObjectId::Compound(id.value())).inside("graphic"))?;
                let looks = graphic.looks().iter();
                paged(
                    looks.map(|look| LookView::of(graphic, look)).collect(),
                    page,
                )
            }
            Self::Formats {} => paged(
                project.formats().iter().map(FrameFormatView::of).collect(),
                page,
            ),
            Self::Tables {} => paged(project.tables().iter().map(TableView::of).collect(), page),
            Self::TableRows { table } => {
                let id: TableId = field(table, &around, "table")?;
                let table = project.tables().get(id);
                let table =
                    table.ok_or_else(|| gone(&ObjectId::Table(id.value())).inside("table"))?;
                let rows = table.sheet().rows().iter();
                let rows = rows.map(|cells| TableRow {
                    cells: cells.clone(),
                });
                paged(rows.collect(), page)
            }
            Self::TrackedObjects {} => {
                let objects = project.tracked_objects().iter();
                let objects = objects.map(|own| TrackedObjectView::of(own, project));
                paged(objects.collect(), page)
            }
            Self::TrackedPath { object } => {
                let id: TrackedId = field(object, &around, "object")?;
                let object = project.tracked_objects().get(id);
                let name = ObjectId::TrackedObject(id.value());
                let object = object.ok_or_else(|| gone(&name).inside("object"))?;
                let points = object.path().points().iter();
                paged(points.map(PathPoint::write).collect(), page)
            }
            Self::Instruments {} => {
                let instruments = project.instruments().iter();
                let instruments = instruments.map(|(id, own)| InstrumentView::of(project, id, own));
                paged(instruments.collect(), page)
            }
            Self::InstrumentCatalogue {} => {
                let nodes = sound_nodes::offered_instruments();
                paged(nodes.map(InstrumentDescription::of).collect(), page)
            }
            Self::Patterns {} => {
                let patterns = project.patterns().iter();
                let patterns = patterns.map(|(id, own)| PatternView::of(project, id, own));
                paged(patterns.collect(), page)
            }
            Self::PatternNotes { pattern } => {
                let id: PatternId = field(pattern, &around, "pattern")?;
                let pattern = project.patterns().get(id);
                let name = ObjectId::Pattern(id.value());
                let pattern = pattern.ok_or_else(|| gone(&name).inside("pattern"))?;
                paged(NoteView::all(id, pattern).collect(), page)
            }
            Self::ClipNotes { clip } => {
                let clip = clip_of(project, field(clip, &around, "clip")?)?;
                paged(PlayedNoteView::all(project, clip), page)
            }
            Self::Knobs {} => paged(knob_families(project.settings().frame_size()), page),
            Self::Catalogue {} => {
                let effects = effect_catalog::built_in::effects().iter();
                let effects = effects.chain(sound_nodes::effects());
                paged(
                    effects
                        .map(|effect| EffectDescription::of(effect))
                        .collect(),
                    page,
                )
            }
        }
    }
}

/// Читает поле входа и подписывает отказ его именем.
fn field<T: Wire>(value: T, around: &Around<'_>, name: &'static str) -> Result<T::Model, Fault> {
    value.read(around).map_err(|fault| fault.inside(name))
}

/// Код эффекта или перехода. У неизвестного эффекта он тоже бывает: проект везёт его копию.
fn effect_code(project: &Project, of: &ObjectId) -> Result<EffectCode, Fault> {
    let kind = match of {
        ObjectId::Effect(number) => {
            let id = EffectId::from_value(*number);
            let mut stacks = parts::stacks(project);
            stacks.find_map(|(_, stack)| Some(stack.instance(id)?.kind()))
        }
        ObjectId::Transition(number) => {
            let id = TransitionId::from_value(*number);
            let mut transitions = project.transitions().iter();
            let found = transitions.find(|transition| transition.id() == id);
            found.map(Transition::kind)
        }
        other => return Err(Fault::new(reasons::OBJECT_WRONG_KIND).about(other.clone())),
    };
    let kind = kind.ok_or_else(|| gone(of))?;
    let files = match kind {
        EffectKind::Catalog(settings) => Some(settings.effect().files()),
        EffectKind::Unknown(effect) => effect.copy.as_deref(),
        // У таблицы цвета кода нет: её числа отдаёт `lut.get`.
        EffectKind::Lut(_) => None,
    };
    let absent = || missing(reasons::EFFECT_HAS_NO_CODE).about(of.clone());
    files.map(EffectCode::of).ok_or_else(absent)
}

fn outside_of(clip: &Clip) -> Vec<OutsideKnobNow> {
    use document::model::outside::OutsideValue as Model;
    let Some(outside) = clip.outside() else {
        return Vec::new();
    };
    let own = |id: Id| {
        let words = outside.words().get(&id).cloned().map(Model::Words);
        let picture = || outside.pictures().get(&id).copied().map(Model::Picture);
        let value = || outside.values().get(&id).cloned().map(Model::Knob);
        words.or_else(picture).or_else(value)
    };
    let knobs = outside.face().iter().map(|knob| OutsideKnobNow {
        knob: Key::write(&knob.id),
        title: knob.name.clone(),
        home: OutsideValue::write(&knob.home),
        own: Wire::write(&own(knob.id)),
    });
    knobs.collect()
}

/// Объект по имени. Клипы, дорожки, маркеры и переходы ищут в открытом монтаже, остальное — во всём проекте.
fn object_view(project: &Project, object: &ObjectId) -> Result<ObjectView, Fault> {
    let found = match object {
        ObjectId::Project => Some(ObjectView::Project(Box::new(ProjectView::of(project)))),
        ObjectId::Media(number) => {
            let media = project.media_source(MediaId::from_value(*number));
            media.map(|media| ObjectView::Media(Box::new(MediaView::of(media))))
        }
        ObjectId::Track(number) => {
            let track = project.track(TrackId::from_value(*number));
            track.map(|track| ObjectView::Track(Box::new(TrackView::of(project, track))))
        }
        ObjectId::Clip(number) => {
            let mut clips = placed(project);
            let found = clips.find(|(_, clip)| clip.id().value() == *number);
            found.map(|(track, clip)| {
                ObjectView::Clip(Box::new(ClipView::of(project, clip, track.id())))
            })
        }
        ObjectId::Effect(number) => parts::stacks(project).find_map(|(owner, stack)| {
            let mut effects = stack.instances().iter();
            let effect = effects.find(|effect| effect.id().value() == *number)?;
            Some(ObjectView::Effect(Box::new(EffectView::of(effect, owner))))
        }),
        ObjectId::EffectFolder(number) => parts::stacks(project).find_map(|(_, stack)| {
            let mut folders = stack.folders().iter();
            let folder = folders.find(|folder| folder.id.value() == *number)?;
            Some(ObjectView::Folder(FolderView::of(folder)))
        }),
        ObjectId::SharedEffect(number) => shared_view(project, *number),
        ObjectId::Mask(number) => {
            let mask = parts::find_mask(project, *number);
            mask.map(|mask| ObjectView::Mask(Box::new(mask)))
        }
        ObjectId::Motion(number) => placed(project).find_map(|(_, clip)| {
            let mut motions = clip.motions().as_slice().iter();
            let motion = motions.find(|motion| motion.id().value() == *number)?;
            Some(ObjectView::Motion(Box::new(MotionView::of(motion))))
        }),
        ObjectId::Transition(number) => {
            let id = TransitionId::from_value(*number);
            let mut transitions = project.transitions().iter();
            let transition = transitions.find(|transition| transition.id() == id);
            transition.map(|own| ObjectView::Transition(Box::new(TransitionView::of(own))))
        }
        ObjectId::Marker(number) => {
            let id = MarkerId::from_value(*number);
            let mut markers = project.markers().iter();
            let marker = markers.find(|marker| marker.id() == id);
            marker.map(|marker| ObjectView::Marker(MarkerView::of(marker)))
        }
        ObjectId::Compound(number) => {
            let graphic = project.compound(CompoundId::from_value(*number));
            graphic.map(|graphic| ObjectView::Graphic(Box::new(GraphicView::of(project, graphic))))
        }
        ObjectId::Look { compound, look } => {
            let graphic = project.compound(CompoundId::from_value(*compound));
            graphic.and_then(|graphic| {
                let mut looks = graphic.looks().iter();
                let found = looks.find(|own| own.id().as_str() == look.as_str())?;
                Some(ObjectView::Look(LookView::of(graphic, found)))
            })
        }
        ObjectId::Format(format) => {
            let mut formats = project.formats().iter();
            let found = formats.find(|own| own.id().as_str() == format.as_str());
            found.map(|format| ObjectView::Format(FrameFormatView::of(format)))
        }
        ObjectId::Table(number) => {
            let table = project.tables().get(TableId::from_value(*number));
            table.map(|table| ObjectView::Table(Box::new(TableView::of(table))))
        }
        ObjectId::TrackedObject(number) => {
            let own = project
                .tracked_objects()
                .get(TrackedId::from_value(*number));
            own.map(|own| ObjectView::TrackedObject(Box::new(TrackedObjectView::of(own, project))))
        }
        ObjectId::LinkGroup(number) => {
            let linked = placed(project)
                .filter(|(_, clip)| clip.link().is_some_and(|link| link.value() == *number));
            let rows: Vec<_> = linked
                .map(|(track, clip)| ClipRow::of(clip, track.id()))
                .collect();
            (!rows.is_empty()).then_some(ObjectView::Linked(rows))
        }
        ObjectId::Pin { clip, pin } => PinNumber::new(*pin).and_then(|pin| {
            let clip = project.clip(ClipId::from_value(*clip))?;
            parts::pin_view(clip.id(), clip.pins()?, pin).map(mark)
        }),
        ObjectId::Zone { clip, zone } => ZoneNumber::new(*zone).and_then(|zone| {
            let clip = project.clip(ClipId::from_value(*clip))?;
            parts::zone_view(clip.id(), clip.copies()?, zone).map(mark)
        }),
        ObjectId::Force { clip, force } => ForceNumber::new(*force).and_then(|force| {
            let clip = project.clip(ClipId::from_value(*clip))?;
            parts::force_view(clip.id(), clip.simulation()?, force).map(mark)
        }),
        ObjectId::Instrument(number) => {
            let id = InstrumentId::from_value(*number);
            let own = project.instruments().get(id);
            own.map(|own| ObjectView::Instrument(Box::new(InstrumentView::of(project, id, own))))
        }
        ObjectId::Pattern(number) => {
            let id = PatternId::from_value(*number);
            let own = project.patterns().get(id);
            own.map(|own| ObjectView::Pattern(Box::new(PatternView::of(project, id, own))))
        }
        ObjectId::Note(number) => {
            let note = NoteView::find(project, NoteId::from_value(*number));
            note.map(|note| ObjectView::Note(Box::new(note)))
        }
        // Вида, о котором язык ещё не знает, в проекте быть не может.
        _ => None,
    };
    found.ok_or_else(|| gone(object).inside("object"))
}

/// Чтение объекта открытого монтажа. `None` — такого здесь нет.
pub(crate) fn object_in(project: &Project, object: &ObjectId) -> Option<Value> {
    object_view(project, object)
        .ok()
        .map(|view| value_of(&view))
}

/// Под какими полями чтения объекты держат своё имя.
const NAMES: [&str; 2] = ["name", "title"];

/// Имя объекта, каким его видит человек. `None` — своего у него нет или такого объекта здесь нет.
pub fn title_of(project: &Project, object: &ObjectId) -> Option<String> {
    let view = object_in(project, object)?;
    let named = NAMES.iter().find_map(|field| view.get(field)?.as_str());
    named.map(str::to_owned)
}

fn mark(view: MarkView) -> ObjectView {
    ObjectView::Mark(Box::new(view))
}

fn shared_view(project: &Project, number: u64) -> Option<ObjectView> {
    let effects = parts::stacks(project).flat_map(|(owner, stack)| {
        let effects = stack.instances().iter();
        let effects = effects.filter(|effect| {
            let shared = effect.shared();
            shared.is_some_and(|shared| shared.id.value() == number)
        });
        let views = effects.map(|effect| EffectView::of(effect, owner.clone()));
        views.collect::<Vec<_>>()
    });
    let effects: Vec<_> = effects.collect();
    (!effects.is_empty()).then_some(ObjectView::Shared(effects))
}
