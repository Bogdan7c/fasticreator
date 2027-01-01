//! `tracking.attach`: находит, что лежит под точкой кадра, и ставит рядом клип, который там бросили, или ограничивает найденным эффект.
//!
//! Путь цели ищет другая служба, [`tracking.object.search`](super::super::search), и идёт он минуты. А встать на место клип должен сразу, поэтому это две работы: правка этой
//! дописывается к броску, а в итоге лежит готовый вход второй — `search`. Отменяется всё вместе.
//!
//! Что под точкой, заказчик мог уже знать: окно подсвечивает это под рукой, и человек выбирает из нескольких. Тогда он называет найденное сам ([`AttachInput::seen`]), и на кадр
//! больше не смотрят.
use super::{
    super::{
        firsts::{First, Firsts, Stood, Tied},
        footage::{Footage, Witnessed, print_of},
        masks::showing::{clue_at, shown},
        search::{Followed, SearchInput, Subject},
        uncut::Uncut,
    },
    Aiming,
    beside::{Beside, Stand, oval_over},
    eye::SpotEye,
    still::Still,
    target::Target,
};
use crate::{
    editor::{DocumentChange, EditorCommand},
    engine::{laid_area, models::chosen, object_tracking::Sought, ports::input},
    model::{
        ids::{ClipId, EffectId, MaskId, MediaId},
        knowledge::Knowledge,
        mask::{ClueSide, MaskOwner, MaskTemplate, MaskVector},
        project::{Clip, ClipContent, Follower, MaskEdit, PictureSpot, Place, Project, TrackFor},
        time::Time,
        tracking::WhenHidden,
    },
    session::works::{
        craft::{
            About, Asking, Craft, Described, Edit, Inputs, Made, Occupation, Ordered, PriorEdit,
            Replaced, SignsOfLife,
        },
        underway::{Underway, left},
    },
};
use document::file_stamp::ContentMark;
use kernel::{WhileInHand, reasons};
use media_engine::cutouts::{Clue, Hint, Side};
use model_store::Model;
use operations::{
    Fault,
    reasons::{
        CLIP_NOT_FOUND, EFFECT_NOT_FOUND, FOLLOW_REJECTED, TRACK_LOCKED, VALUE_OUT_OF_RANGE,
    },
    wire::{
        Around, Wire as _,
        amounts::FramePoint,
        ids::{Numbered as _, Ref},
        media::ContentMark as WireMark,
        time::Moment,
        tracking as wire,
    },
};
use protocol::{ActsOn, HistoryEffect, OperationId, Refusal, RefusalCode, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

pub const ATTACH: &str = "tracking.attach";

/// К чему привязывают.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Wished {
    /// К лицу под точкой, а нет его — к предмету.
    #[default]
    Thing,
    /// Только к лицу.
    Face,
    /// К плоской поверхности: клип ляжет на неё с наклоном. Эффект на поверхность не кладут.
    Surface,
}

/// Как клип встаёт возле лица или предмета. На поверхность он ложится всегда одинаково.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stance {
    /// Рядом: над целью, под ней или где поставили, как выбрал человек в настройках. Так встают титры.
    Beside,
    /// Поверх: лицо закрывает целиком, на предмет ложится и больше него не становится. Так встают видео и картинки.
    Over,
    /// Остаётся там и таким, каким поставили. Так встают фигуры и частицы: ими обводят и закрывают.
    Stays,
}

/// Что под точкой, если заказчик это уже знает.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Seen {
    subject: Subject,
    /// Файл, на картинке которого это увидели.
    media: Ref<MediaId>,
    /// Какой его кадр смотрели. Под точкой теперь другой файл или другой кадр — найденному не верят и смотрят заново.
    moment: Moment,
    /// Каким тогда было содержимое файла: `content` из чтения медиа. Ещё не известно — не присылайте `seen` вовсе: неизвестный файл за прежний не считают.
    content: WireMark,
    /// Углы на картинке файла, в долях её ширины от середины.
    corners: wire::Corners,
    /// Какое из прочтений сети это было. Нужно, только чтобы вырезать по предмету эффект.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reading: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AttachInput {
    /// Где это: ветка, монтаж, вид и формат кадра. Не названо — главный монтаж ветки, которую вы показываете, в основном кадре.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<protocol::Place>,
    /// Клип, который поставили. С `effect` — клип, на котором этот эффект лежит.
    clip: Ref<ClipId>,
    /// Эффект, который ограничат: на лице он поедет за лицом, на предмете будет обрезан по его очертаниям.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effect: Option<Ref<EffectId>>,
    /// Момент монтажа, в который на кадр смотрят.
    at: Moment,
    /// Точка кадра: в пикселях проекта от его середины.
    point: FramePoint,
    #[serde(default)]
    to: Wished,
    /// Что под точкой, если это уже известно. Тогда на кадр не смотрят.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seen: Option<Seen>,
    /// Не названо — по клипу: титр и графика встают рядом, видео и картинка — поверх, остальное не сдвинется.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stance: Option<Stance>,
    /// Правка, которой клип или эффект поставили: отменятся они вместе.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    completes: Option<PriorEdit>,
    /// Ключ прежней просьбы, operation, которую эта повторяет: пока смотрели на кадр, картинку под точкой подвинули. Ставят по нынешнему монтажу, но клип целиком: разрезали
    /// его — ответ `tracking.clip_cut`, привязали к другому — `job.target_changed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repeats: Option<OperationId>,
}

/// Что поставили.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dropped {
    Clip(ClipId),
    /// Эффект на клипе, который уже был.
    Effect {
        clip: ClipId,
        effect: EffectId,
    },
}

impl Dropped {
    pub const fn clip(self) -> ClipId {
        match self {
            Self::Clip(clip) | Self::Effect { clip, .. } => clip,
        }
    }

    /// Стоит ли оно ещё в открытом монтаже.
    pub fn is_here(self, document: &Project) -> bool {
        let clip = document.clip(self.clip());
        clip.is_some_and(|clip| match self {
            Self::Clip(_) => true,
            Self::Effect { effect, .. } => clip.effects().instance(effect).is_some(),
        })
    }

    /// Картинка, на которой ищут. `at` — точка кадра.
    pub fn spot_under(
        self,
        document: &Project,
        (moment, at): (Time, MaskVector),
        knowledge: &Knowledge,
    ) -> Option<PictureSpot> {
        match self {
            // Эффект меняет тот самый клип, что под рукой, даже если искать на нём нечего.
            Self::Effect { clip, .. } => {
                let is_moving = document.is_trackable(document.clip(clip)?);
                let spot = document.own_picture(clip, moment, knowledge);
                spot.filter(|_| is_moving)
            }
            Self::Clip(own) => spot_among(document, (moment, at), knowledge, Some(own)),
        }
    }
}

/// Картинка под точкой, а мимо всех — верхняя: лица на ней видно и издалека. `own` — только что поставленное: оно лежит выше всех, но целились не в него.
pub fn spot_among(
    document: &Project,
    (moment, at): (Time, MaskVector),
    knowledge: &Knowledge,
    own: Option<ClipId>,
) -> Option<PictureSpot> {
    let mut spots = document.pictures_shown(moment, knowledge);
    spots.retain(|spot| Some(spot.clip) != own);
    let mut under = spots.iter();
    let under = under.position(|spot| spot.on_picture(at).is_some());
    (!spots.is_empty()).then(|| spots.swap_remove(under.unwrap_or(0)))
}

/// То же от своего кода.
#[derive(Clone, Copy, Debug)]
pub struct Aimed {
    pub dropped: Dropped,
    pub at: Time,
    pub point: MaskVector,
    pub to: Wished,
    pub seen: Option<(Target, SeenOn)>,
    pub stance: Option<Stance>,
    pub completes: Option<PriorEdit>,
}

impl AttachInput {
    pub fn of((variant, place): (VariantId, Place), aimed: &Aimed) -> Self {
        let effect = match aimed.dropped {
            Dropped::Clip(_) => None,
            Dropped::Effect { effect, .. } => Some(effect),
        };
        Self {
            place: Some(operations::place_name(place, variant)),
            clip: Ref::write(&aimed.dropped.clip()),
            effect: effect.as_ref().map(Ref::write),
            at: Moment::write(&aimed.at),
            point: FramePoint::write(&aimed.point),
            to: aimed.to,
            seen: aimed.seen.map(|(own, on)| Seen {
                subject: own.subject,
                media: Ref::write(&on.source),
                moment: Moment::write(&on.moment),
                content: WireMark::write(&on.content),
                corners: wire::Corners::write(&own.on_picture),
                reading: own.reading,
            }),
            stance: aimed.stance,
            completes: aimed.completes,
            repeats: None,
        }
    }
}

/// Картинка, на которой увидели цель.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeenOn {
    source: MediaId,
    /// Кадр файла.
    moment: Time,
    /// Содержимое файла.
    content: ContentMark,
}

impl SeenOn {
    /// Та, что под точкой в этом документе. `None` — каким файл был, ещё не узнали: сказать потом, тот ли он, будет нельзя.
    pub fn under(document: &Project, spot: &PictureSpot) -> Option<Self> {
        let source = document.media_source(spot.source)?;
        Some(Self {
            source: spot.source,
            moment: spot.moment,
            content: source.content_mark()?,
        })
    }

    /// Лежит ли в файле то самое содержимое. Проект подмены на диске не замечает. Диск молчит — это не «да»: посмотрят заново, и почему файл не открылся, скажет тот, кто его откроет. Ходит на диск.
    fn is_in(&self, file: &Path) -> bool {
        self.content.is_in(file) == Some(true)
    }
}

/// Чем кончилось, из итога работы.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attached {
    pub found: Subject,
    /// Маска, которой ограничили эффект.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mask: Option<String>,
    /// Готовый вход поиска пути. Нет его — искать нечего: предмет для эффекта вырезает другая служба.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<SearchInput>,
    /// Версия, которой вышла правка.
    #[serde(default, skip_serializing)]
    revision: Option<PriorEdit>,
}

impl Attached {
    pub fn of(told: &Value) -> Option<Self> {
        let own: Self = serde_json::from_value(told.clone()).ok()?;
        let revision = own.revision;
        Some(Self {
            // Путь дописывают к той правке, которой клип встал на место.
            search: own.search.map(|search| search.completing(revision)),
            ..own
        })
    }

    pub fn mask(&self) -> Option<MaskId> {
        MaskId::of_name(&self.mask.as_ref()?.parse().ok()?)
    }
}

/// Сети, которые видят предмет и поверхность. Лица находит встроенная.
struct Networks {
    things: Model,
    surfaces: Model,
    /// Отделяет вещь от такой же ровной рядом. Без неё поверхности видны и так.
    cutout: Model,
}

pub struct AttachErrand {
    dropped: Dropped,
    first: Arc<First>,
    /// Ключ этой просьбы: поиск пути её продолжает.
    operation: OperationId,
    place: Place,
    variant: VariantId,
    at: Time,
    point: MaskVector,
    to: Wished,
    /// Что под точкой, и где это увидели. `None` — на кадр ещё предстоит посмотреть.
    seen: Option<(Target, SeenOn)>,
    /// Как встать. Не сказано — решает содержимое клипа.
    stance: Option<Stance>,
    /// Клип тем временем поставили рукой: он остаётся там, а за целью едет оттуда.
    keeps_place: bool,
    /// За чем клип ехал, когда его отпустили. `None` — ведут не его: маску для эффекта эта работа заведёт сама.
    tied: Option<Tied>,
    completes: Option<PriorEdit>,
    spot: PictureSpot,
    still: Still,
    networks: Networks,
}

pub(in super::super) struct AttachDropped(pub Firsts);

/// Под точкой ничего нет.
fn nothing_here(to: Wished) -> Refusal {
    let refusal = Refusal::new(RefusalCode::NotFound).because(reasons::TRACKING_NOTHING_HERE);
    refusal.with("to", json!(to))
}

impl Craft for AttachDropped {
    type Input = AttachInput;
    type Errand = AttachErrand;

    fn described(&self) -> Described {
        Described {
            id: ATTACH,
            summary: "Привязывает клип или эффект к тому, что видно в точке кадра. Клип встаёт возле лица или предмета, эффект ограничивается им. Итог называет найденное и готовый \
                      вход поиска пути, search: закажите с ним tracking.object.search, и привязанное поедет за целью.",
            doing: "Looking at the picture",
            // Рука своя: в общей очереди нейросетей бросок ждал бы конца чужого поиска, а человек ждёт его тут же.
            occupation: Occupation::Ahead("aim"),
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::OneStep,
            answer: Map::new(),
            refusals: &[
                CLIP_NOT_FOUND,
                EFFECT_NOT_FOUND,
                VALUE_OUT_OF_RANGE,
                TRACK_LOCKED,
                FOLLOW_REJECTED,
                reasons::TRACKING_CLIP_CUT,
                reasons::JOB_TARGET_CHANGED,
                operations::reasons::MEDIA_HAS_NO_PICTURE,
                reasons::TRACKING_NOTHING_HERE,
                reasons::TRACKING_SURFACES_ABSENT,
                reasons::MASKS_MODEL_ABSENT,
                reasons::MEDIA_FILE_MISSING,
                reasons::MEDIA_FILE_UNREADABLE,
                reasons::MEDIA_FILE_CHANGED,
                reasons::ENGINE_NOT_HERE,
                reasons::ENGINE_FAILED,
            ],
        }
    }

    fn variant_of(&self, input: &AttachInput) -> Option<VariantId> {
        input.place.as_ref().map(|place| place.variant)
    }

    fn order(
        &self,
        input: AttachInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<AttachErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let gone = |fault: Fault| Refusal::from(fault).in_field("place");
        let place = input.place.as_ref();
        let place = place.map_or(Ok(Place::MAIN), operations::place_of);
        let place = place.map_err(gone)?;
        let document = frozen.document.seen_from(place, &frozen.knowledge);
        let document = document.map_err(|error| gone(operations::fault_of_place(error)))?;
        let names = input::no_names();
        let around = Around::new(&document, &names, &frozen.knowledge);
        let clip = input::field(input.clip, &around, "clip")?;
        let effect = input.effect;
        let effect = effect.map(|own| input::field(own, &around, "effect"));
        let dropped = match effect.transpose()? {
            None => Dropped::Clip(clip),
            Some(effect) => Dropped::Effect { clip, effect },
        };
        if document.clip(clip).is_none() {
            let refusal = Refusal::new(RefusalCode::NotFound).because(CLIP_NOT_FOUND);
            return Err(refusal.in_field("clip").with("clip", clip.name()));
        }
        if !dropped.is_here(&document) {
            let refusal = Refusal::new(RefusalCode::NotFound).because(EFFECT_NOT_FOUND);
            return Err(refusal.in_field("effect"));
        }
        if input.to == Wished::Surface && effect_of(dropped).is_some() {
            return Err(super::super::footage::out_of_range("to"));
        }
        let at = input::field(input.at, &around, "at")?;
        let point = input::field(input.point, &around, "point")?;
        let seen = input.seen.map(|own| {
            let on_picture = input::field(own.corners, &around, "seen.corners")?;
            let target = Target {
                subject: own.subject,
                on_picture,
                reading: own.reading,
            };
            let on = SeenOn {
                source: input::field(own.media, &around, "seen.media")?,
                moment: input::field(own.moment, &around, "seen.moment")?,
                content: input::field(own.content, &around, "seen.content")?,
            };
            Ok::<_, Refusal>((target, on))
        });
        let seen = seen.transpose()?;
        let spot = dropped.spot_under(&document, (at, point), &frozen.knowledge);
        let spot = spot.ok_or_else(|| nothing_here(input.to).in_field("at"))?;
        if effect_of(dropped).is_none() {
            // Отказала бы в этом и вторая работа, но клип к тому времени уже стоял бы на новом месте.
            let may_follow = document.may_follow(clip, spot.source);
            may_follow.map_err(|_| {
                let refusal = Refusal::new(RefusalCode::NotAllowedHere);
                refusal.because(FOLLOW_REJECTED).in_field("clip")
            })?;
        }
        let still = Still::of(&frozen.document, (spot.source, spot.moment), "at")?;
        // Под точкой уже другая картинка — цель на ней ищут заново: прежняя осталась на прежней.
        let under = SeenOn::under(&frozen.document, &spot);
        let seen = seen.filter(|(_, on)| Some(*on) == under);
        let asked = asking.asked;
        let former = input.repeats.as_ref();
        // О такой просьбе забыли — эта начинает сначала: сверять ей почти нечего, смотрят здесь на один кадр.
        let first = former.and_then(|former| self.0.of(asked, former));
        let first = first.unwrap_or_else(|| {
            let uncut = Uncut::of(&document, clip);
            let stood = document.clip(clip).map(Stood::of);
            let first = First::about(still.film(), uncut).standing(stood);
            Arc::new(match effect_of(dropped) {
                None => first.leading(Tied::of(&frozen.document, Follower::Clip(clip))),
                Some(_) => first,
            })
        });
        // Разрежут — ставить возле цели нечего.
        first.check_uncut(&frozen.document)?;
        // Место, выбранное рукой после броска, важнее найденного.
        let keeps_place = document.clip(clip).is_some_and(|own| first.is_moved(own));
        self.0.remember(asking, &first);
        let tied = first.tied_of(Follower::Clip(clip));
        let choices = &asking.settings.objects;
        let catalogue = asking.models;
        let errand = AttachErrand {
            dropped,
            first,
            operation: asked.operation.clone(),
            place,
            variant: frozen.variant,
            at,
            point,
            to: input.to,
            seen,
            stance: input.stance,
            keeps_place,
            tied,
            completes: input.completes,
            spot,
            still,
            networks: Networks {
                things: choices.cutting.networks(catalogue)[0].clone(),
                surfaces: chosen(&catalogue.surfaces, choices.aiming.surfaces.as_deref()).clone(),
                cutout: chosen(&catalogue.tracking, choices.searching.network.as_deref()).clone(),
            },
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Картинка под точкой и то, что поставили. Из вида самого клипа вход — только место, и то если его меняют: переставили рукой — решили позже броска.
    fn inputs(&self, errand: &AttachErrand, document: &Project, knowledge: &Knowledge) -> Inputs {
        let seen = document.seen_from(errand.place, knowledge).ok();
        let uncut = errand.first.uncut();
        let is_cut = uncut.is_some_and(|own| own.is_cut(document));
        let here = seen.filter(|seen| !is_cut && errand.dropped.is_here(seen));
        let stands = here.as_ref().and_then(|seen| match errand.dropped {
            Dropped::Clip(clip) => {
                let own = seen.clip(clip);
                let own = own.filter(|own| errand.is_to_move(seen, own))?;
                Some(("stands".to_owned(), Stood::of(own).print()))
            }
            Dropped::Effect { .. } => None,
        });
        let spot = here.and_then(|seen| {
            let under = (errand.at, errand.point);
            errand.dropped.spot_under(&seen, under, knowledge)
        });
        let source = errand.spot.source;
        let picture = Footage::input(document, source);
        let spot = spot.map(|spot| ("spot".to_owned(), print_of(&format!("{spot:?}"))));
        let own = picture.into_iter().chain(spot).chain(stands);
        Inputs::of(own).with_files(document.media_source(source))
    }

    /// Привязка брошенного: заменит её поиск пути, но просят об обоих сразу. Привязали его тем временем к другому — ставить возле найденного уже незачем.
    fn replaces(&self, errand: &AttachErrand, document: &Project, _: &Knowledge) -> Vec<Replaced> {
        let tied = errand.tied.map(|own| own.now_in(document));
        tied.map(Tied::replaced).into_iter().collect()
    }

    fn replaced_at_first(&self, errand: &AttachErrand) -> Option<Vec<Replaced>> {
        Some(errand.tied.map(Tied::replaced).into_iter().collect())
    }

    fn make(&self, errand: &AttachErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let film = errand.still.film();
        let file = film.witnessed();
        let seen = errand.seen;
        let seen = seen.filter(|(_, on)| on.is_in(&film.file));
        let target = match seen {
            Some((target, _)) => target,
            None => {
                let target = errand.look(underway)?;
                errand.first.found_in(film);
                target
            }
        };
        file.is_same()?;
        let aiming = underway.settings().objects.aiming.clone();
        Ok(Made::edit(errand.edit(target, aiming, file)))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::super::trials::attach()
    }
}

const fn effect_of(dropped: Dropped) -> Option<EffectId> {
    match dropped {
        Dropped::Clip(_) => None,
        Dropped::Effect { effect, .. } => Some(effect),
    }
}

/// Как встаёт такой клип, если заказчик не сказал.
fn stance_of(document: &Project, content: &ClipContent) -> Stance {
    match content {
        ClipContent::Text { .. } => Stance::Beside,
        ClipContent::Media(_) => Stance::Over,
        ClipContent::Compound(own) if document.is_graphic(*own) => Stance::Beside,
        ClipContent::Compound(_) => Stance::Over,
        _ => Stance::Stays,
    }
}

impl AttachErrand {
    /// Меняют ли клипу место. Стоит он там, где отпустили, — и переставлять его можно сколько угодно.
    fn is_to_move(&self, document: &Project, own: &Clip) -> bool {
        let stance = self.stance;
        let stance = stance.unwrap_or_else(|| stance_of(document, own.content()));
        !self.keeps_place && stance != Stance::Stays
    }

    /// Смотрит на кадр.
    fn look(&self, underway: &Underway<'_>) -> Result<Target, Refusal> {
        let choices = &underway.settings().objects.aiming;
        let mut eye = (underway.tools().objects.means.eye)(underway)?;
        let found = match self.to {
            Wished::Surface => self.surface(eye.as_mut(), underway)?,
            Wished::Thing | Wished::Face => {
                let face = self.face(eye.as_mut(), choices, underway)?;
                match face {
                    None if self.to == Wished::Thing => {
                        self.thing(eye.as_mut(), choices, underway)?
                    }
                    face => face,
                }
            }
        };
        found.ok_or_else(|| nothing_here(self.to).in_field("point"))
    }

    fn face(
        &self,
        eye: &mut dyn SpotEye,
        choices: &Aiming,
        underway: &Underway<'_>,
    ) -> Result<Option<Target>, Refusal> {
        let faces = self.still.faces(eye, choices.least_sure_face, underway)?;
        Ok(Target::face(&self.spot, self.point, &faces))
    }

    fn thing(
        &self,
        eye: &mut dyn SpotEye,
        choices: &Aiming,
        underway: &Underway<'_>,
    ) -> Result<Option<Target>, Refusal> {
        // Мимо картинки предмета быть не может.
        let Some(hint) = self.hint() else {
            return Ok(None);
        };
        let question = (hint, &self.networks.things);
        let answer = self.still.things(eye, question, underway)?;
        Ok(Target::object(&self.spot, &answer, &choices.background))
    }

    fn surface(
        &self,
        eye: &mut dyn SpotEye,
        underway: &Underway<'_>,
    ) -> Result<Option<Target>, Refusal> {
        let Some(at) = self.spot.on_picture(self.point) else {
            return Ok(None);
        };
        let networks = (&self.networks.surfaces, &self.networks.cutout);
        let at = [f64::from(at.x), f64::from(at.y)];
        let facets = self.still.surfaces(eye, at, networks, underway)?;
        Ok(Target::surface(&facets))
    }

    fn hint(&self) -> Option<Hint> {
        let at = self.spot.share_at(self.point)?;
        let side = Side::Object;
        Hint::new(None, &[Clue { at, side }])
    }

    /// Правка, а с нею и рассказ: что нашли и какой путь искать дальше.
    fn edit(&self, target: Target, aiming: Aiming, file: Witnessed) -> Edit {
        let told = Arc::<Mutex<Map<String, Value>>>::default();
        let own = Arc::clone(&told);
        let job = Attaching {
            dropped: self.dropped,
            whose: (self.variant, self.place),
            under: (self.at, self.point),
            to: self.to,
            stance: self.stance,
            keeps_place: self.keeps_place,
            first: Arc::clone(&self.first),
            completes: self.completes,
            operation: self.operation.clone(),
            target,
            aiming,
        };
        Edit {
            place: self.place,
            while_in_hand: WhileInHand::Waits,
            completes: self.completes,
            told: Box::new(move |_| {
                let told = told.lock().unwrap_or_else(PoisonError::into_inner);
                told.clone()
            }),
            // Пока человек вёл рукой, файл могли и подменить.
            last_look: Box::new(move || file.is_same()),
            commands: Box::new(move |batch| {
                let attached = job.lay(batch)?;
                let attached = serde_json::to_value(attached);
                let Ok(Value::Object(attached)) = attached else {
                    return Err(left().into());
                };
                *own.lock().unwrap_or_else(PoisonError::into_inner) = attached;
                Ok(())
            }),
        }
    }
}

/// Найденное на пути в документ.
struct Attaching {
    dropped: Dropped,
    whose: (VariantId, Place),
    under: (Time, MaskVector),
    to: Wished,
    /// Как встать. Не сказано — решает содержимое клипа.
    stance: Option<Stance>,
    /// Клип тем временем поставили рукой: он остаётся там, а за целью едет оттуда.
    keeps_place: bool,
    first: Arc<First>,
    completes: Option<PriorEdit>,
    operation: OperationId,
    target: Target,
    aiming: Aiming,
}

impl Attaching {
    /// Ставит на место. Где оно, считают по нынешнему документу: пока смотрели на кадр, клип могли и подвинуть.
    fn lay(&self, batch: &mut document::editor::Batch) -> Result<Attached, kernel::NotMade> {
        let knowledge = batch.knowledge().clone();
        let document = batch.document()?;
        let spot = self.dropped.spot_under(document, self.under, &knowledge);
        let spot = spot.ok_or_else(left)?;
        let on_frame = spot.on_frame(self.target.on_picture);
        // Ради кого искать путь и стал ли документ другим.
        let (follower, is_changed) = match self.dropped {
            Dropped::Clip(clip) => {
                let command = self.stand(document, clip, on_frame, &knowledge);
                let is_changed = command.is_some();
                if let Some(command) = command {
                    batch.take(command)?;
                }
                (Some(Follower::Clip(clip)), is_changed)
            }
            Dropped::Effect { clip, effect } => {
                let template = self.template(&spot, on_frame).ok_or_else(left)?;
                let owner = MaskOwner::Effect(effect);
                let edit = MaskEdit::Add { owner, template };
                let change = batch.take(EditorCommand::EditClipMask { clip, edit })?;
                let DocumentChange::MaskAdded { mask, .. } = *change else {
                    return Err(left().into());
                };
                let follower = Follower::Mask { clip, mask };
                self.first.leads(Tied::of(batch.document()?, follower));
                (Some(follower), true)
            }
        };
        let mask = match follower {
            Some(Follower::Mask { mask, .. }) => Some(mask.name()),
            _ => None,
        };
        self.first.lays(is_changed, self.completes);
        // Предмет для эффекта вырезает другая служба, и пути ему не нужно.
        let is_cut_out = mask.is_some() && self.target.subject == Subject::Object;
        let follower = follower.filter(|_| !is_cut_out);
        let completes = self.completes.filter(|_| !is_changed);
        let search = follower.map(|follower| {
            // Рамку, по которой можно вести, такая цель не даёт.
            self.search(batch.document()?, &spot, follower, completes)
                .ok_or_else(|| kernel::NotMade::from(nothing_here(self.to)))
        });
        Ok(Attached {
            found: self.target.subject,
            mask,
            search: search.transpose()?,
            revision: None,
        })
    }

    /// `None` — клип уже стоит как надо.
    fn stand(
        &self,
        document: &Project,
        clip: ClipId,
        on_frame: crate::model::tracking::Corners,
        knowledge: &Knowledge,
    ) -> Option<EditorCommand> {
        let beside = match self.target.subject {
            Subject::Face => Beside::face(on_frame, &self.aiming),
            Subject::Object => Beside::object(on_frame, &self.aiming),
            // На поверхность клип ложится вместе с привязкой.
            Subject::Surface => None,
        }?;
        let (at, dropped) = self.under;
        let frame = document.settings().frame_size();
        let own = document.clip(clip).filter(|_| !self.keeps_place)?;
        let style = own.style();
        let area = laid_area(document, clip, at, knowledge)?;
        let stance = self.stance;
        let stood = match stance.unwrap_or_else(|| stance_of(document, own.content())) {
            Stance::Beside => Stand::of(style, area, |area| beside.title(area, dropped, frame)),
            Stance::Over => Stand::of(style, area, |area| beside.picture(area, dropped)),
            Stance::Stays => return None,
        };
        let edits = stood.edits_since(style);
        (!edits.is_empty()).then_some(EditorCommand::EditClipStyle { clip, edits })
    }

    /// Чем ограничить эффект.
    fn template(
        &self,
        spot: &PictureSpot,
        on_frame: crate::model::tracking::Corners,
    ) -> Option<MaskTemplate> {
        if self.target.subject == Subject::Face {
            return Some(oval_over(on_frame, spot, &self.aiming));
        }
        let (_, point) = self.under;
        let clue = clue_at(spot, point, ClueSide::Object)?;
        let mut object = shown(spot, None, vec![clue]);
        object.reading = self.target.reading;
        Some(MaskTemplate::cut_out(object))
    }

    fn search(
        &self,
        document: &Project,
        spot: &PictureSpot,
        follower: Follower,
        completes: Option<PriorEdit>,
    ) -> Option<SearchInput> {
        let outline = spot.outline_of(self.target.on_picture)?;
        let place = document.place_on(TrackFor::Follower(follower), spot, outline)?;
        let surface = (self.target.subject == Subject::Surface).then_some(self.target.on_picture);
        let when_hidden = match follower {
            Follower::Mask { .. } => self.aiming.hidden_face,
            _ => WhenHidden::default(),
        };
        let (at, _) = self.under;
        let input = SearchInput::of(self.whose, &Sought::from(&place), self.target.subject);
        let input = input.repeating(self.operation.clone()).shown_on(spot.clip);
        Some(input.on_surface(surface).leading(Some(Followed {
            who: follower,
            at,
            when_hidden,
            completes,
        })))
    }
}
