//! `tracking.object.search`: находит обведённый предмет на всех кадрах файла и заводит его в проекте.
//!
//! Обводят в файле, а не в монтаже: `source`, кадр файла и рамка на нём. Поэтому клип под предметом можно двигать, резать и красить, пока поиск идёт. Команда языка
//! `tracking.follow` — другое: она привязывает клип к предмету, который уже есть.
//!
//! Заодно можно повести за предметом титр, маску или конец линии: [`SearchInput::attach`]. Не станет его к концу поиска — предмет всё равно останется, ведь путь
//! ждали не ради одной привязки. А кто бросил клип на лицо и передумал, тому и путь не нужен: это говорит [`Attach::completes`].
use super::{
    firsts::{First, Firsts, Stood},
    footage::{Footage, Part, Witnessed, file_changed, out_of_range, print_of},
    known_paths::{OwnPath, Seeker},
    networks::{Called, NetworkInput},
    path,
    seeking::Seeking,
    uncut::Uncut,
};
use crate::{
    editor::{DocumentChange, EditorCommand},
    engine::{
        laid_area,
        object_tracking::{Sought, order_for},
        ports::input,
    },
    model::{
        ids::{ClipId, MediaId, ObjectId},
        knowledge::Knowledge,
        project::{Follower, Place, Project, TrackingEdit},
        time::Time,
        tracking::{Corners, ObjectSpec, SurfaceFit, WhenHidden},
    },
    session::works::{
        craft::{
            About, Asking, Craft, Described, Edit, Inputs, Made, Occupation, Ordered, PriorEdit,
            Replaced, SignsOfLife, Telling,
        },
        tools::Memory,
        underway::{Underway, left},
    },
};
use kernel::{Reading, ReadingAsked, WhileInHand, reasons};
use media_engine::error::EngineError;
use operations::{
    Fault,
    reasons::{FOLLOW_REJECTED, MEDIA_HAS_NO_PICTURE, VALUE_OUT_OF_RANGE},
    wire::{
        Around, Wire,
        ids::{Numbered as _, Ref},
        time::{Moment, SourceMoment},
        tracking as wire,
    },
};
use protocol::{ActsOn, HistoryEffect, OperationId, Refusal, RefusalCode, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

pub const SEARCH: &str = "tracking.object.search";

/// Поле входа, которым повтор называет прежнюю просьбу: здесь и у привязки.
pub const REPEATS: &str = "repeats";

/// Под каким именем в итоге лежит найденный предмет.
const OBJECT: &str = "object";
/// Под каким — поехало ли за ним то, что просили повести.
const ATTACHED: &str = "attached";

/// За чем следят. По этому предмет называют, если заказчик имени не дал: «Face 1».
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Subject {
    #[default]
    Object,
    Face,
    Surface,
}

impl Subject {
    const fn word(self) -> &'static str {
        match self {
            Self::Object => "Object",
            Self::Face => "Face",
            Self::Surface => "Surface",
        }
    }

    /// «Object 3»: первое имя, которое ещё не занято.
    pub fn free_name(self, is_taken: impl Fn(&str) -> bool) -> String {
        let word = self.word();
        let mut names = (1..).map(|number: u32| format!("{word} {number}"));
        // Чисел больше, чем предметов: свободное найдётся.
        names.find(|name| !is_taken(name)).unwrap_or_default()
    }
}

/// Кого повести за найденным предметом.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Attach {
    who: wire::Follower,
    /// Момент монтажа, в который оно не сдвинется.
    at: Moment,
    #[serde(default)]
    when_hidden: wire::WhenHidden,
    /// Правка, к которой это продолжение: отменятся они вместе. С нею и путь нужен только ради привязки: не станет того, кого ведут, — поиск кончится `outdated`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    completes: Option<PriorEdit>,
}

/// То же от своего кода.
#[derive(Clone, Copy, Debug)]
pub struct Followed {
    pub who: Follower,
    pub at: Time,
    pub when_hidden: WhenHidden,
    pub completes: Option<PriorEdit>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchInput {
    /// Где это: ветка, а для того, кого поведут, — ещё монтаж, вид и формат кадра. Не названо — главный монтаж ветки, которую вы показываете, в основном кадре.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<protocol::Place>,
    /// Видео из библиотеки, в котором ищут.
    source: Ref<MediaId>,
    /// Кадр файла, на котором предмет обвели.
    drawn_at: SourceMoment,
    /// Рамка вокруг предмета на этом кадре.
    outline: wire::Outline,
    /// Углы плоской поверхности на нём же, в долях ширины картинки. Названы — то, что поведут, ляжет на неё.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    surface: Option<wire::Corners>,
    /// Какую часть файла смотреть; кадр с рамкой лежит внутри. Не названа — весь файл.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    span: Option<Part>,
    #[serde(default)]
    subject: Subject,
    /// Как назвать. Не названо — по виду и номеру: «Object 1».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    name: Option<String>,
    /// Нейросеть в помощь. Не названа — как просил человек в настройках.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    network: Option<NetworkInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attach: Option<Attach>,
    /// Клип, на котором предмет показали. Одно видео бывает в кадре дважды, и ведут тогда за этой копией. Не назван — за ближайшей.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shown_on: Option<Ref<ClipId>>,
    /// Ключ прежней просьбы, operation, которую эта повторяет или продолжает: пока ту исполняли, монтаж поменялся. Ищут уже по нынешнему, но в том же ролике и ради целого клипа:
    /// переехал ролик — ищут, стал другим — ответ `media.file_changed`, разрезали клип из `attach` — `tracking.clip_cut`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repeats: Option<OperationId>,
}

impl SearchInput {
    /// Та же просьба от своего кода.
    pub fn of((variant, place): (VariantId, Place), sought: &Sought, subject: Subject) -> Self {
        Self {
            place: Some(operations::place_name(place, variant)),
            source: Ref::write(&sought.source),
            drawn_at: SourceMoment::write(&sought.drawn_at),
            outline: Wire::write(&sought.outline),
            surface: None,
            span: Some(Part::write(sought.span)),
            subject,
            name: None,
            network: None,
            attach: None,
            shown_on: None,
            repeats: None,
        }
    }

    /// Клип, на который показывали.
    #[must_use]
    pub fn shown_on(self, clip: ClipId) -> Self {
        let shown_on = Some(Ref::write(&clip));
        Self { shown_on, ..self }
    }

    /// Углы поверхности, по которой щёлкнули.
    #[must_use]
    pub fn on_surface(self, corners: Option<Corners>) -> Self {
        let surface = corners.as_ref().map(Wire::write);
        Self { surface, ..self }
    }

    /// Кого повести.
    #[must_use]
    pub fn leading(self, followed: Option<Followed>) -> Self {
        let attach = followed.map(|own| Attach {
            who: Wire::write(&own.who),
            at: Moment::write(&own.at),
            when_hidden: Wire::write(&own.when_hidden),
            completes: own.completes,
        });
        Self { attach, ..self }
    }

    /// Найденное допишут к этой правке, если другая не названа.
    #[must_use]
    pub fn completing(mut self, edit: Option<PriorEdit>) -> Self {
        if let Some(attach) = &mut self.attach {
            attach.completes = attach.completes.or(edit);
        }
        self
    }

    /// Что, где и ради кого просят искать, словами этого монтажа. `None` — чего-то из названного в нём уже нет.
    pub fn read_in(&self, document: &Project, knowledge: &Knowledge) -> Option<Read> {
        let names = input::no_names();
        let around = Around::new(document, &names, knowledge);
        let part = self.span.clone()?.read(&around).ok()?;
        Some(Read {
            sought: Sought {
                source: self.source.clone().read(&around).ok()?,
                drawn_at: self.drawn_at.clone().read(&around).ok()?,
                outline: self.outline.clone().read(&around).ok()?,
                span: part,
            },
            subject: self.subject,
            surface: self.surface.clone().and_then(|own| own.read(&around).ok()),
            followed: self.attach.clone().and_then(|own| own.read(&around).ok()),
            shown_on: (self.shown_on.clone()).and_then(|own| own.read(&around).ok()),
        })
    }

    /// Спрос с поиска тот же, что с этой просьбы.
    #[must_use]
    pub(super) fn repeating(self, repeats: OperationId) -> Self {
        let repeats = Some(repeats);
        Self { repeats, ..self }
    }
}

/// Просьба, прочитанная своим кодом.
#[derive(Clone, Copy, Debug)]
pub struct Read {
    pub sought: Sought,
    pub subject: Subject,
    pub surface: Option<Corners>,
    pub followed: Option<Followed>,
    /// Клип, на который показывали, если он ещё есть.
    pub shown_on: Option<ClipId>,
}

/// Что вышло: предмет и поехало ли за ним то, что просили. `None` — вести никого не просили.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoundObject {
    pub object: ObjectId,
    pub is_attached: Option<bool>,
}

/// Найденное из итога работы.
pub fn found(told: &Value) -> Option<FoundObject> {
    let object = told.get(OBJECT)?.as_str()?.parse().ok()?;
    Some(FoundObject {
        object: ObjectId::of_name(&object)?,
        is_attached: told.get(ATTACHED).and_then(Value::as_bool),
    })
}

pub struct SearchErrand {
    sought: Sought,
    file: PathBuf,
    profile: Option<color::Profile>,
    surface: Option<Corners>,
    subject: Subject,
    name: Option<String>,
    network: Option<Called>,
    followed: Option<Followed>,
    /// Где он стоит.
    place: Place,
    variant: VariantId,
    first: Arc<First>,
    /// За чем ехал ведомый в миг просьбы: [`tie_of`]. `None` — вести некого.
    tied: Option<u64>,
    /// Правка, к которой найденное допишут: отменятся они вместе.
    joins: Option<PriorEdit>,
    shown_on: Option<ClipId>,
}

pub(super) struct Search(pub Firsts);

impl Craft for Search {
    type Input = SearchInput;
    type Errand = SearchErrand;

    fn described(&self) -> Described {
        Described {
            id: SEARCH,
            summary: "Ищет обведённый предмет на всех кадрах файла и заводит его в проекте одной правкой. Заодно ведёт за ним титр, маску или конец \
                      линии. Что уже нашлось, пока поиск идёт, говорит tracking.path.",
            doing: "Tracking an object",
            occupation: Occupation::Networks,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::OneStep,
            answer: Map::new(),
            refusals: &[
                MEDIA_HAS_NO_PICTURE,
                VALUE_OUT_OF_RANGE,
                FOLLOW_REJECTED,
                reasons::TRACKING_CLIP_CUT,
                reasons::MEDIA_FILE_MISSING,
                reasons::MEDIA_FILE_CHANGED,
                reasons::MODEL_UNKNOWN,
                reasons::TRACKING_MODEL_ABSENT,
                reasons::ENGINE_NOT_HERE,
                reasons::ENGINE_FAILED,
            ],
        }
    }

    fn variant_of(&self, input: &SearchInput) -> Option<VariantId> {
        input.place.as_ref().map(|place| place.variant)
    }

    fn order(
        &self,
        input: SearchInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<SearchErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let source = input::field(input.source, &around, "source")?;
        let drawn_at = input::field(input.drawn_at, &around, "drawn_at")?;
        let outline = input::field(input.outline, &around, "outline")?;
        if !outline.is_sound() {
            return Err(out_of_range("outline"));
        }
        let surface = input.surface;
        let surface = surface.map(|own| input::field(own, &around, "surface"));
        let surface = surface.transpose()?;
        let footage = Footage::of(&frozen.document, source, "source")?;
        let span = footage.part((input.span, "span"), (drawn_at, "drawn_at"), &around)?;
        let gone = |fault: Fault| Refusal::from(fault).in_field("place");
        let place = input.place.as_ref();
        let place = place.map_or(Ok(Place::MAIN), operations::place_of);
        let place = place.map_err(gone)?;
        let asked = asking.asked;
        let first = input.repeats.as_ref().map(|former| {
            let first = self.0.of(asked, former);
            first.ok_or_else(|| file_changed(source).in_field("repeats"))
        });
        let first = first.transpose()?;
        // Формат, в котором обводили, могли убрать. Того, кого ведут, видно и в ближайшем.
        let place = match first {
            Some(_) => frozen.document.nearest_place(place),
            None => place,
        };
        let seen = frozen.document.seen_from(place, &frozen.knowledge);
        let seen = seen.map_err(|error| gone(operations::fault_of_place(error)))?;
        let around = Around::new(&seen, &names, &frozen.knowledge);
        let followed = input.attach.map(|own| own.read(&around)).transpose()?;
        let shown_on = input
            .shown_on
            .map(|own| input::field(own, &around, "shown_on"));
        let shown_on = match shown_on.transpose() {
            // Пока искали, эту копию убрали. Предмет всё равно нужен, а поедут за той, что осталась.
            Err(_) if input.repeats.is_some() => None,
            shown_on => shown_on?,
        };
        let network = Called::of(
            input.network,
            &asking.settings.objects.searching,
            asking.models,
        )?;
        // Путь нужен только ради него: нет его — и искать незачем.
        let only_for = followed.filter(|own| own.completes.is_some());
        if only_for.is_some_and(|own| !is_here(&seen, own.who)) {
            let refusal = Refusal::new(RefusalCode::NotFound).because(FOLLOW_REJECTED);
            return Err(refusal.in_field("attach.who"));
        }
        let first = first.unwrap_or_else(|| {
            let uncut = followed.and_then(|own| Uncut::of(&seen, own.who.clip()));
            let stood = followed.and_then(|own| seen.clip(own.who.clip()));
            let first = First::about(footage.file.clone(), uncut);
            Arc::new(first.standing(stood.map(Stood::of)))
        });
        if only_for.is_some() {
            first.check_uncut(&frozen.document)?;
        }
        self.0.remember(asked, &first);
        let completes = followed.and_then(|own| own.completes);
        let errand = SearchErrand {
            sought: Sought {
                source,
                drawn_at,
                outline,
                span,
            },
            file: footage.file,
            profile: footage.profile,
            surface,
            subject: input.subject,
            name: input.name,
            network,
            followed,
            place,
            variant: frozen.variant,
            shown_on,
            joins: completes.filter(|edit| first.may_join(*edit)),
            first,
            tied: followed.and_then(|own| tie_of(&frozen.document, own.who)),
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Клип с предметом можно двигать и красить: ищут в файле. А ведомый — вход, только когда путь нужен ему одному. Где он стоит, не вход вовсе: искать из-за этого минуты заново незачем, место
    /// сверяют, когда найденное ложится.
    fn inputs(&self, errand: &SearchErrand, document: &Project, _: &Knowledge) -> Inputs {
        let source = errand.sought.source;
        let whose = errand.followed.filter(|own| own.completes.is_some());
        let whose = whose.filter(|own| is_anywhere(document, own.who));
        // Разрезали — путь доехал бы до одной половины, а вторая осталась бы стоять.
        let uncut = errand.first.uncut();
        let whose = whose.filter(|_| !uncut.is_some_and(|own| own.is_cut(document)));
        let whose = whose.map(|own| ("follower".to_owned(), print_of(&own.who)));
        // Формат или графику, где он стоит, убрали: вести его там больше негде, и заказчик решает, что дальше.
        let place = errand.followed.map(|_| errand.place);
        let place = place.filter(|place| document.check_place(*place).is_ok());
        let place = place.map(|_| ("place".to_owned(), 1));
        let picture = Footage::input(document, source).into_iter();
        let own = picture.chain(whose).chain(place);
        Inputs::of(own).with_files(document.media_source(source))
    }

    /// Привязка ведомого: найденный путь заменит её своей. Привязали его тем временем к другому — это сделано позже, и трогать нельзя. Ведомого убрали — и затирать нечего: предмет всё равно нужен.
    fn replaces(&self, errand: &SearchErrand, document: &Project, _: &Knowledge) -> Vec<Replaced> {
        let own = errand.followed.zip(errand.tied);
        let own = own.map(|(own, tied)| {
            let now = tie_of(document, own.who).unwrap_or(tied);
            Replaced::of("follow", &now)
        });
        own.into_iter().collect()
    }

    /// Место того, что бросили на поверхность. Не тронули — ляжет на неё, а сдвинули, пока искали, — останется, где поставили.
    #[cfg(test)]
    fn keeps(&self, errand: &SearchErrand, document: &Project, _: &Knowledge) -> Option<u64> {
        let own = errand.followed.filter(|_| errand.surface.is_some())?;
        let mut clips = document.clips_everywhere();
        let clip = clips.find(|clip| clip.id() == own.who.clip())?;
        Some(Stood::of(clip).print())
    }

    fn make(&self, errand: &SearchErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let tools = underway.tools();
        let sought = errand.sought;
        // Раньше сетей: чужой ролик узнают сразу, а не через минуту загрузки.
        let file = Witnessed::before(&errand.file, sought.source);
        errand.first.check_footage(&errand.file, sought.source)?;
        let called = errand.network.as_ref();
        let recognition = called.map(|own| own.recognition(tools)).transpose()?;
        let order = order_for(
            &sought,
            errand.file.clone(),
            errand.profile,
            recognition.flatten(),
        );
        let own_path = tools.objects.memory.paths.begin(Seeker {
            job: underway.job(),
            variant: errand.variant,
            project: underway.project(),
        });
        let seeking = Seeking {
            underway,
            path: &own_path,
            outline: sought.outline,
            source: sought.source,
            share: Default::default(),
        };
        (tools.objects.means.seek)(&order, &seeking)?;
        file.is_same()?;
        if own_path.path().is_none() {
            return Err(seeking.failed(&EngineError::NothingToTrack));
        }
        Ok(Made::edit(errand.edit(own_path, file)))
    }

    fn readings(&self) -> Vec<Telling> {
        vec![path::described()]
    }

    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        path::read(asked, &memory.objects.paths)
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::trials::search()
    }
}

impl SearchErrand {
    /// Предмет и привязка — одна правка. Путь отпускают вместе с нею: пока человек ведёт рукой, итог ждёт, а найденное должно быть видно.
    fn edit(&self, own_path: OwnPath, file: Witnessed) -> Edit {
        let (sought, surface, followed) = (self.sought, self.surface, self.followed);
        let (subject, name) = (self.subject, self.name.clone());
        let shown_on = self.shown_on;
        let first = Arc::clone(&self.first);
        let laid = Arc::<Mutex<Option<FoundObject>>>::default();
        let told = Arc::clone(&laid);
        Edit {
            // Предмет один на все монтажи ветки. Место важно только тому, кого ведут.
            place: followed.map_or(Place::MAIN, |_| self.place),
            while_in_hand: WhileInHand::Waits,
            completes: self.joins,
            told: Box::new(move |_| {
                let laid = *told.lock().unwrap_or_else(PoisonError::into_inner);
                let object = laid.map(|own| json!(own.object.name()));
                let attached = laid.and_then(|own| own.is_attached);
                let object = object.map(|object| (OBJECT.to_owned(), object));
                let attached = attached.map(|is_so| (ATTACHED.to_owned(), json!(is_so)));
                object.into_iter().chain(attached).collect()
            }),
            // Найденное ждёт руки, а файл тем временем могли и подменить.
            last_look: Box::new(move || file.is_same()),
            commands: Box::new(move |batch| {
                let knowledge = batch.knowledge().clone();
                let document = batch.document()?;
                let path = own_path.path().ok_or_else(left)?;
                let is_taken = |name: &str| {
                    let mut objects = document.tracked_objects().iter();
                    objects.any(|object| object.name() == name)
                };
                let name = name.clone();
                let name = name.unwrap_or_else(|| subject.free_name(is_taken));
                // Пока искали, ведомого могли и убрать. Предмета это не отменяет. А разрезали — путь достался бы одной половине, и на другой размытие молча встало бы: не ведут ни одну и говорят об этом.
                let is_cut = first.uncut().is_some_and(|own| own.is_cut(document));
                let still = followed.filter(|own| !is_cut && is_here(document, own.who));
                // На поверхность кладут то, что стоит, где отпустили. Место, выбранное рукой, важнее: оттуда и поедет.
                let to_lay = still.filter(|own| {
                    let clip = document.clip(own.who.clip());
                    clip.is_some_and(|clip| !first.is_moved(clip))
                });
                let lay =
                    to_lay.and_then(|own| laid_area(document, own.who.clip(), own.at, &knowledge));
                let object = Box::new(ObjectSpec {
                    name,
                    source: sought.source,
                    drawn_at: sought.drawn_at,
                    outline: sought.outline,
                    surface: surface.map_or_else(SurfaceFit::default, |corners| {
                        SurfaceFit::placed(sought.drawn_at, corners)
                    }),
                    path,
                    checked: Vec::new(),
                    made_from: None,
                    shown_on,
                });
                let edit = TrackingEdit::Add {
                    object,
                    attach: still.map(|own| own.who),
                    at: followed.map_or(Time::ZERO, |own| own.at),
                    lay,
                    when_hidden: followed.map_or_else(Default::default, |own| own.when_hidden),
                };
                let change = batch.take(EditorCommand::EditTracking(edit))?;
                if let DocumentChange::ObjectTracked { object } = *change {
                    let found = FoundObject {
                        object,
                        is_attached: followed.map(|_| still.is_some()),
                    };
                    *laid.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
                }
                Ok(())
            }),
        }
    }
}

impl Attach {
    /// `around` — монтаж, где стоит тот, кого поведут.
    fn read(self, around: &Around<'_>) -> Result<Followed, Refusal> {
        Ok(Followed {
            who: input::field(self.who, around, "attach.who")?,
            at: input::field(self.at, around, "attach.at")?,
            when_hidden: input::field(self.when_hidden, around, "attach.when_hidden")?,
            completes: self.completes,
        })
    }
}

/// Есть ли он в открытом монтаже.
fn is_here(document: &Project, follower: Follower) -> bool {
    let clip = document.clip(follower.clip());
    clip.is_some_and(|clip| match follower {
        Follower::Clip(_) | Follower::LineEnd { .. } | Follower::Frame(_) => true,
        Follower::Mask { mask, .. } => clip.mask(mask).is_some(),
    })
}

/// За чем он едет сейчас. `None` — его самого больше нет.
fn tie_of(document: &Project, follower: Follower) -> Option<u64> {
    let mut clips = document.clips_everywhere();
    let clip = clips.find(|clip| clip.id() == follower.clip())?;
    let told = match follower {
        Follower::Clip(_) => format!("{:?}", clip.follow()),
        Follower::Mask { mask, .. } => format!("{:?}", clip.mask(mask)?.follow()),
        Follower::LineEnd { end, .. } => format!("{:?}", clip.shape()?.tie(end)),
        Follower::Frame(_) => format!("{:?}", clip.steadiness().map(|own| own.mode())),
    };
    Some(print_of(&told))
}

/// То же во всех монтажах сразу: входы сверяют по документу, какой он лежит, а не каким его видно с чьего-то места.
fn is_anywhere(document: &Project, follower: Follower) -> bool {
    let mut clips = document.clips_everywhere();
    let clip = clips.find(|clip| clip.id() == follower.clip());
    clip.is_some_and(|clip| match follower {
        Follower::Clip(_) | Follower::LineEnd { .. } | Follower::Frame(_) => true,
        Follower::Mask { mask, .. } => clip.mask(mask).is_some(),
    })
}
