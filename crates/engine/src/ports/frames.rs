//! Ресурс `project.frame`: кадр подтверждённого проекта.
use super::{
    ServingLimits,
    asker::Asker,
    input, journal,
    montages::{Lacking, MontageKey, Montages, Need},
    noted::{ColourTold, NotedPath},
    studio::go_on,
    workshop::Kit,
};
use crate::{
    black_box::Witness,
    frame_look::{FrameLook, ToolInput, Unapplied},
    model::{
        ids::{ClipId, EffectId},
        project::{FrameFormat, Place, Project, SequenceId},
    },
    plan::Purpose,
    timeline::to_media_time,
    whole_montage::Show,
};
use kernel::{Frozen, LentBytes, Offer, Supply, Wanted, reasons};
use media_engine::{
    render::{ColourPath, FrameRenderer, Handout, MostPoints, RenderPace, RenderedFrame},
    scopes::ScopePainter,
    stacks::FramePrint,
    time::{MediaRange, MediaTime},
    timeline::{PixelSize, Timeline},
};
use operations::wire::{
    Around,
    ids::{ClipRef, EffectRef},
    time::Moment,
};
use protocol::{
    ActsOn, Capability, CapabilityKind, ColorMeaning, CopyCost, Delivery, HistoryEffect, Refusal,
    RefusalCode, ResourceShape, Right,
};
use schemars::JsonSchema;
use serde::Deserialize;
use std::{
    num::NonZeroU64,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};
use trace::FrameTrace;

pub(super) const FRAME: &str = "project.frame";

/// Байтов на точку картинки: у каждого из четырёх каналов свой.
const POINT: u64 = 4;

/// Шире этого картинок у видеокарты не бывает. Не настройка: предел железа.
const WIDEST: u32 = 16_384;

/// Какой кадр нужен. У ресурса и у чтений о кадре вход один.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct FrameInput {
    /// Момент монтажа. Рисуется кадр, в который он попал.
    pub at: Moment,
    /// Рамка, в которую вписать кадр; пропорции остаются. Не названа — кадр проекта.
    #[serde(default)]
    pub within: Option<Room>,
    #[serde(default)]
    pub quality: Quality,
    #[serde(default)]
    pub if_lacking: IfLacking,
    #[serde(default)]
    pub look: Look,
}

/// Рамка в точках.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Room {
    #[schemars(range(min = 1, max = 16_384))]
    width: u32,
    #[schemars(range(min = 1, max = 16_384))]
    height: u32,
}

/// Насколько точно считать.
#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum Quality {
    /// Так, как кадр ляжет в файл.
    #[default]
    Final,
    /// Веществу, которому это разрешили, хватит черновика.
    Draft,
}

impl Quality {
    const fn purpose(self) -> Purpose {
        match self {
            Self::Final => Purpose::Final,
            Self::Draft => Purpose::Editing,
        }
    }
}

/// Что делать, когда готово ещё не всё: не посчитан путь камеры, нет копии без шума, потерян файл.
#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum IfLacking {
    /// Отдать как есть и назвать недостающее в `lacking`.
    #[default]
    Show,
    /// Отказать: «позже», `resource.lacking`.
    Refuse,
}

impl IfLacking {
    pub fn check(self, lacking: &Lacking) -> Result<(), Refusal> {
        match self {
            Self::Refuse if !lacking.is_empty() => Err(lacking.refusal()),
            _ => Ok(()),
        }
    }
}

/// Какую сторону монтажа показать.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(tag = "show", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Look {
    /// Кадр целиком.
    #[default]
    Finished,
    /// Без этих правок.
    WithoutEffects { effects: Vec<OwnEffect> },
    /// Эти клипы без единой правки.
    Bare { clips: Vec<ClipRef> },
    /// Эти клипы со своими правками, но без слоёв коррекции над ними.
    WithoutLayers { clips: Vec<ClipRef> },
    /// Место, на которое действует правка: белое на чёрном. Без правки — весь клип.
    Reach {
        clip: ClipRef,
        #[serde(default)]
        effect: Option<EffectRef>,
    },
    /// Кадр в тот миг, когда до этой правки клипа дошла очередь: прежние уже сработали, а она сама, следующие и слои коррекции
    /// над клипом ещё нет.
    BeforeEffect { clip: ClipRef, effect: EffectRef },
    /// То же сразу после этой правки.
    AfterEffect { clip: ClipRef, effect: EffectRef },
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct OwnEffect {
    clip: ClipRef,
    effect: EffectRef,
}

impl Look {
    fn read(self, around: &Around<'_>) -> Result<FrameLook, Refusal> {
        let clips = |clips: Vec<ClipRef>| {
            let clips = clips.into_iter();
            let clips = clips.map(|clip| input::field(clip, around, "look.clips"));
            clips.collect::<Result<Vec<_>, _>>()
        };
        Ok(match self {
            Self::Finished => FrameLook::Finished,
            Self::WithoutEffects { effects } => {
                let effects = effects.into_iter().map(|own| {
                    let fields = ["look.effects.clip", "look.effects.effect"];
                    own_effect(around, (own.clip, own.effect), fields)
                });
                FrameLook::WithoutEffects(effects.collect::<Result<_, Refusal>>()?)
            }
            Self::Bare { clips: own } => FrameLook::Bare(clips(own)?),
            Self::WithoutLayers { clips: own } => FrameLook::WithoutLayers(clips(own)?),
            Self::Reach { clip, effect } => FrameLook::Reach(vec![match effect {
                Some(effect) => {
                    let own = own_effect(around, (clip, effect), LOOK_FIELDS)?;
                    (own.0, Some(own.1))
                }
                None => (input::field(clip, around, LOOK_FIELDS[0])?, None),
            }]),
            Self::BeforeEffect { clip, effect } => {
                stage(around, (clip, effect), Unapplied::WholeEffect)?
            }
            Self::AfterEffect { clip, effect } => {
                stage(around, (clip, effect), Unapplied::Nothing)?
            }
        })
    }
}

/// Как клип и его правку называют в просьбе о виде.
const LOOK_FIELDS: [&str; 2] = ["look.clip", "look.effect"];

/// Правка этого самого клипа. Правка, которая есть, но стоит на другом клипе, на дорожке или на самом файле, здесь не найдена.
fn own_effect(
    around: &Around<'_>,
    (clip, effect): (ClipRef, EffectRef),
    [clip_field, effect_field]: [&'static str; 2],
) -> Result<(ClipId, EffectId), Refusal> {
    let clip = input::field(clip, around, clip_field)?;
    let effect = input::field(effect, around, effect_field)?;
    let owner = around.project.clip(clip);
    if owner.is_none_or(|owner| owner.effects().instance(effect).is_none()) {
        return Err(Refusal::new(RefusalCode::NotFound).in_field(effect_field));
    }
    Ok((clip, effect))
}

/// Кадр посреди правок клипа.
fn stage(
    around: &Around<'_>,
    own: (ClipRef, EffectRef),
    not_yet_applied: Unapplied,
) -> Result<FrameLook, Refusal> {
    let (clip, effect) = own_effect(around, own, LOOK_FIELDS)?;
    let input = ToolInput::new(around.project, clip, Some(effect), not_yet_applied);
    Ok(FrameLook::ToolInput(input))
}

pub(super) fn described(limits: &ServingLimits) -> Capability {
    Capability {
        id: FRAME.to_owned(),
        kind: CapabilityKind::Resource,
        summary: format!(
            "Кадр проекта таким, каким он ляжет в файл. Чужому процессу он приходит байтами, и длинная сторона такой \
             картинки не больше {}; клиенту внутри программы — текстурой видеокарты, без копии.",
            limits.picture_side
        ),
        input: input::schema_of::<FrameInput>(),
        output: serde_json::json!({ "type": "null" }),
        rights: vec![Right::ReadFrames],
        rights_by_input: Vec::new(),
        acts_on: ActsOn::OneVariant,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: [
            reasons::CARD_NOT_OPENED,
            reasons::MOMENT_OUTSIDE,
            reasons::PICTURE_TOO_LARGE,
            reasons::RESOURCE_LACKING,
            reasons::LEASE_DELIVERY,
            reasons::ENGINE_FAILED,
        ]
        .map(str::to_owned)
        .to_vec(),
    }
}

/// Разобранная просьба.
pub(super) struct FrameOrder {
    pub need: Need,
    at: MediaTime,
    within: Option<Room>,
    quality: Quality,
    if_lacking: IfLacking,
    handing: Handing,
    asker: Asker,
}

impl FrameOrder {
    /// Кадр, который нужен самому счёту и никому не показан: чего не хватило, скажет ответ. Веществу довольно черновика: цвет у него тот же, а чистового ждали бы минуты.
    pub(super) fn for_counting(
        (frozen, place): (&Frozen, Place),
        at: MediaTime,
        look: FrameLook,
    ) -> Self {
        let quality = Quality::Draft;
        Self {
            need: Need {
                frozen: frozen.clone(),
                place,
                purpose: quality.purpose(),
                show: Show::Picture(look),
            },
            at,
            within: None,
            quality,
            if_lacking: IfLacking::Show,
            handing: Handing::Texture,
            asker: Asker::nobody(),
        }
    }
}

/// Какой кадр монтажа рисуют: миг, рамка и точность. Одинаковые дают одну и ту же картинку.
#[derive(PartialEq)]
pub(super) struct FrameWish(MediaTime, Option<Room>, Quality);

/// Каким путём отдать кадр.
#[derive(Clone, Copy)]
pub(super) enum Handing {
    /// Текстурой, без копии.
    Texture,
    /// Байтами, не длиннее этой стороны.
    Bytes { side: u32 },
}

/// Разбирает просьбу в потоке клиента: ошибка в ней мастера не отвлекает. Первым отвечает, сколько байт кадр займёт.
pub(super) fn order(
    wanted: &Wanted<'_>,
    limits: &ServingLimits,
    witness: Witness,
) -> Result<(u64, FrameOrder), Refusal> {
    let input: FrameInput = input::read(wanted.input)?;
    let handing = wanted
        .deliveries
        .iter()
        .find_map(|delivery| match delivery {
            Delivery::Shared => Some(Handing::Texture),
            Delivery::Raw => Some(Handing::Bytes {
                side: limits.picture_side.get(),
            }),
            Delivery::Exported | Delivery::Encoded => None,
        });
    let handing = handing
        .ok_or_else(|| Refusal::new(RefusalCode::Unavailable).because(reasons::LEASE_DELIVERY))?;
    let asker = Asker::new(witness, wanted.client, wanted.frozen.variant);
    frame_of(input, (&wanted.frozen, wanted.place), handing, asker)
}

/// Разбирает, какой кадр нужен. `place` — монтаж, о котором просьба.
pub(super) fn frame_of(
    input: FrameInput,
    (frozen, place): (&Frozen, Place),
    handing: Handing,
    asker: Asker,
) -> Result<(u64, FrameOrder), Refusal> {
    let (document, knowledge) = (&frozen.document, &frozen.knowledge);
    let names = input::no_names();
    let at = input::field(input.at, &Around::new(document, &names, knowledge), "at")?;
    // Клипы называют в том монтаже, о котором просьба, и кадр у него может быть свой.
    let seen = standing_at(document, place)?;
    let look = input.look.read(&Around::new(&seen, &names, knowledge))?;
    let bytes = price_of(&seen, place, (input.within, handing))?;
    let order = FrameOrder {
        need: Need {
            frozen: frozen.clone(),
            place,
            purpose: input.quality.purpose(),
            show: Show::Picture(look),
        },
        at: to_media_time(at),
        within: input.within,
        quality: input.quality,
        if_lacking: input.if_lacking,
        handing,
        asker,
    };
    Ok((bytes, order))
}

/// Сколько займёт готовый кадр. Собирать ради цены весь монтаж незачем: размер кадра видно и по документу. `seen` открыт на
/// монтаже, о котором просьба.
fn price_of(
    seen: &Project,
    place: Place,
    (within, handing): (Option<Room>, Handing),
) -> Result<u64, Refusal> {
    // Формат бывает только у главного монтажа: содержимое составного клипа живёт в своём кадре.
    let format = place
        .format
        .filter(|_| place.sequence == SequenceId::Root)
        .and_then(|format| seen.formats().get(format));
    let frame = format.map_or_else(|| seen.settings().frame_size(), FrameFormat::size);
    let canvas = PixelSize {
        width: frame.width(),
        height: frame.height(),
    };
    size_of(canvas, within, handing).map(bytes_of)
}

fn bytes_of(size: PixelSize) -> u64 {
    u64::from(size.width) * u64::from(size.height) * POINT
}

pub(super) fn standing_at(document: &Project, place: Place) -> Result<Project, Refusal> {
    let opened = document.opened_at(place.sequence);
    opened.map_err(|_| Refusal::new(RefusalCode::NotFound).in_field("place"))
}

/// Кадр в видеопамяти для клиента внутри программы. Живёт, пока жива аренда.
pub struct SharedFrame(pub RenderedFrame);

/// Рисует кадры для клиентов.
pub(super) struct FrameCraft {
    montages: Montages,
    tools: Option<Tools>,
    noted: NotedPath,
}

/// Что известно о нарисованном кадре без самой картинки.
pub(super) struct FrameFacts {
    /// Кадр монтажа, в который попал момент.
    pub shown: MediaRange,
    pub size: PixelSize,
    pub lacking: Lacking,
    pub is_draft: bool,
}

impl FrameFacts {
    /// Ответ стоит на двух картинках разом: чего не хватило любой из них, того не хватило и ему.
    pub fn along_with(mut self, other: Self) -> Self {
        self.lacking.join(other.lacking);
        self.is_draft |= other.is_draft;
        self
    }
}

struct Tools {
    renderer: FrameRenderer,
    /// Собирается первой просьбой о байтах.
    handout: Option<Handout>,
    /// Приборы. Собираются первой просьбой о числах кадра.
    scopes: Option<ScopePainter>,
}

/// Нарисованный кадр и чего в нём не хватило.
pub(super) struct Drawn {
    pub frame: RenderedFrame,
    pub facts: FrameFacts,
    /// Пуст, если его не просили.
    pub path: ColourPath,
    print: FramePrint,
}

/// Записывать ли путь цвета, пока кадр рисуют.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ColourNotes {
    Skip,
    Write,
}

impl FrameCraft {
    pub fn new() -> Self {
        Self {
            montages: Montages::default(),
            tools: None,
            noted: NotedPath::default(),
        }
    }

    /// Приборы того же рисовальщика.
    pub fn scopes(&mut self, kit: &Kit) -> &mut ScopePainter {
        let tools = self.tools.get_or_insert_with(|| Tools::new(kit));
        let scopes = &mut tools.scopes;
        scopes.get_or_insert_with(|| ScopePainter::new(kit.gpu.clone()))
    }

    /// Путь цвета кадра. Тот же монтаж, миг и размер — тот же и путь: второй раз его не рисуют. Рисуют, только если кадр этого клиента
    /// сейчас снимают: снимкам нужен сам кадр, а не память о нём.
    pub fn colour_path(
        &mut self,
        order: FrameOrder,
        kit: &Kit,
        stop: &AtomicBool,
    ) -> Result<Arc<ColourTold>, Refusal> {
        let montage = MontageKey::of(&order.need, kit);
        let wish = FrameWish(order.at, order.within, order.quality);
        if order.asker.order().is_none()
            && let Some(known) = self.noted.recall(&montage, &wish)
        {
            order.if_lacking.check(&known.about.lacking)?;
            return Ok(Arc::clone(known));
        }
        let Drawn { facts, path, .. } = self.draw(order, ColourNotes::Write, kit, stop)?;
        let told = Arc::new(ColourTold { about: facts, path });
        self.noted.note(montage, wish, Arc::clone(&told));
        Ok(told)
    }

    /// Рисует кадр, который просили. Дорога одна и та же, что бы с ним ни делали дальше.
    pub fn draw(
        &mut self,
        order: FrameOrder,
        notes: ColourNotes,
        kit: &Kit,
        stop: &AtomicBool,
    ) -> Result<Drawn, Refusal> {
        let revision = order.need.frozen.revision;
        let montage = self.montages.ready(order.need, kit, stop)?;
        let timeline = &montage.timeline;
        let shown = frame_around(timeline, order.at)?;
        let print = FramePrint::of(timeline, shown.start);
        let physics = montage.physics_over(shown);
        let mut lacking = Lacking::of(&montage, shown);
        lacking.note_lacks(&print.lacking);
        let size = size_of(timeline.canvas, order.within, order.handing)?;
        let tools = self.tools.get_or_insert_with(|| {
            order.asker.describe_card(&kit.gpu);
            Tools::new(kit)
        });
        if !lacking.is_empty() {
            self.montages.look_again(kit);
            // Рисовальщик помнит и то, чего на диске не нашёл.
            tools.renderer.close_sources();
        }
        order.if_lacking.check(&lacking)?;
        go_on(stop)?;
        let trace = FrameTrace::ordered(None);
        let drawing = journal::drawing(trace, shown.start, revision);
        let renderer = &mut tools.renderer;
        renderer.work_for(trace);
        renderer.snap_next(order.asker.order());
        let drawn = match notes {
            ColourNotes::Skip => {
                let frame = renderer.render(timeline, shown.start, size);
                frame.map(|frame| (frame, ColourPath::default()))
            }
            ColourNotes::Write => renderer.render_noting(timeline, shown.start, size),
        };
        let (mut frame, path) = drawn.map_err(|error| input::engine_failed(&error))?;
        drawing.end();
        order.asker.got(frame.snaps.take());
        // Клип, который не нарисовался, кадра не отменяет, но промолчать о нём нельзя.
        for issue in &frame.issues {
            eprintln!("Кадр для клиента без клипа {}: {}", issue.clip, issue.error);
        }
        lacking.note(!frame.issues.is_empty(), Lacking::SOURCE);
        // Рисуя, кадр дождался расчёта: раньше спрашивать было не о чем.
        if physics.has_broken() {
            lacking.note(true, Lacking::PHYSICS);
            self.montages.look_again(kit);
        }
        order.if_lacking.check(&lacking)?;
        Ok(Drawn {
            facts: FrameFacts {
                shown,
                size: frame.size,
                is_draft: order.quality == Quality::Draft || !lacking.is_empty(),
                lacking,
            },
            frame,
            path,
            print,
        })
    }

    /// Кадр ресурсом: текстурой или байтами.
    pub fn hand(
        &mut self,
        order: FrameOrder,
        kit: &Kit,
        stop: &AtomicBool,
    ) -> Result<Supply, Refusal> {
        let (variant, revision) = (order.need.frozen.variant, order.need.frozen.revision);
        let (quality, handing) = (order.quality, order.handing);
        let Drawn {
            frame,
            facts,
            print,
            ..
        } = self.draw(order, ColourNotes::Skip, kit, stop)?;
        let FrameFacts {
            size,
            lacking,
            is_draft,
            ..
        } = facts;
        let bytes = bytes_of(size);
        let offer = Offer {
            variant,
            revision,
            shape: ResourceShape::Picture {
                width: size.width,
                height: size.height,
                pixel: "rgba8".to_owned(),
                color: shown_color(),
            },
            delivery: Delivery::Shared,
            cost: CopyCost {
                bytes,
                ..CopyCost::default()
            },
            is_draft,
            // Который из клипов не нарисовался, отпечаток не знает: в другой раз это мог бы быть другой. Такому кадру
            // отпечатка не дают, и за прежний его не примут.
            inputs: if frame.issues.is_empty() {
                print_of(&print, size, quality, &lacking)
            } else {
                String::new()
            },
            lacking: lacking.names(),
            // Дольше общего предела ядро всё равно не отдаст.
            keep_for: Duration::MAX,
        };
        let Handing::Bytes { side } = handing else {
            return Ok(Supply {
                offer,
                resource: Arc::new(SharedFrame(frame)),
            });
        };
        go_on(stop)?;
        let tools = self.tools.get_or_insert_with(|| Tools::new(kit));
        let handout = match &tools.handout {
            Some(ready) => ready,
            None => {
                let built = Handout::build(&kit.gpu);
                let built = built.map_err(|error| input::engine_failed(&error))?;
                tools.handout.insert(built)
            }
        };
        let side = u64::from(side);
        let most = MostPoints(NonZeroU64::new(side * side).unwrap_or(NonZeroU64::MIN));
        let taken = handout.take(&frame, most);
        let taken = taken.map_err(|error| input::engine_failed(&error))?;
        Ok(Supply {
            offer: Offer {
                delivery: Delivery::Raw,
                cost: CopyCost {
                    // Точки складывает подряд шейдер, а процессор читает уже их копию.
                    on_card: 2,
                    to_processor: 1,
                    bytes,
                },
                ..offer
            },
            resource: Arc::new(LentBytes(taken)),
        })
    }

    pub fn put_away(&mut self) {
        self.tools = None;
        self.noted = NotedPath::default();
        self.montages.rest();
    }
}

impl Tools {
    fn new(kit: &Kit) -> Self {
        Self {
            renderer: FrameRenderer::new(kit.gpu.clone(), RenderPace::Offline),
            handout: None,
            scopes: None,
        }
    }
}

/// Цвет готового кадра: те же числа, что идут в файл, и помечены они там так же.
pub(super) fn shown_color() -> ColorMeaning {
    ColorMeaning {
        stage: "display".to_owned(),
        primaries: "bt709".to_owned(),
        transfer: "bt709".to_owned(),
    }
}

/// Кадр монтажа, в который попал момент. Пустой проект показывает свой первый кадр: он чёрный.
fn frame_around(timeline: &Timeline, at: MediaTime) -> Result<MediaRange, Refusal> {
    let is_inside = at == MediaTime::ZERO || (MediaTime::ZERO..timeline.duration).contains(&at);
    if !is_inside {
        return Err(outside("at", timeline.duration));
    }
    let rate = timeline.frame_rate;
    let number = rate.frame_index(at);
    let [start, end] = [number, number + 1].map(|frame| rate.frame_start(frame));
    Ok(MediaRange::new(start, end))
}

pub(super) fn outside(field: &str, duration: MediaTime) -> Refusal {
    Refusal::new(RefusalCode::OutOfRange)
        .because(reasons::MOMENT_OUTSIDE)
        .in_field(field)
        .with("duration_s", duration.as_secs_f64())
}

/// Размер картинки. Названная рамка, которой не выйти за предел, — отказ, а неназванная просто поджимается под него.
fn size_of(
    canvas: PixelSize,
    within: Option<Room>,
    handing: Handing,
) -> Result<PixelSize, Refusal> {
    let most = match handing {
        Handing::Texture => WIDEST,
        Handing::Bytes { side } => side.min(WIDEST),
    };
    let size = match within {
        Some(room) => fitted(canvas, room),
        None if canvas.width.max(canvas.height) <= most => canvas,
        None => fitted(
            canvas,
            Room {
                width: most,
                height: most,
            },
        ),
    };
    if size.width.max(size.height) > most {
        return Err(Refusal::new(RefusalCode::OutOfRange)
            .because(reasons::PICTURE_TOO_LARGE)
            .in_field("within")
            .with("most", most));
    }
    Ok(size)
}

fn fitted(canvas: PixelSize, room: Room) -> PixelSize {
    let [wide, tall] = [canvas.width, canvas.height].map(|side| f64::from(side.max(1)));
    let scale = (f64::from(room.width) / wide).min(f64::from(room.height) / tall);
    let side = |side: f64| (side * scale).round().max(1.0) as u32;
    PixelSize {
        width: side(wide),
        height: side(tall),
    }
}

/// Отпечаток всего, от чего зависит картинка. Недостающее в нём тоже есть: появится оно — отпечаток станет другим.
fn print_of(print: &FramePrint, size: PixelSize, quality: Quality, lacking: &Lacking) -> String {
    let quality = match quality {
        Quality::Final => "final",
        Quality::Draft => "draft",
    };
    let mut text = format!(
        "{:016x}-{}x{}-{quality}",
        print.print.number(),
        size.width,
        size.height
    );
    for name in lacking.names() {
        text.push('-');
        text.push_str(&name);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: PixelSize = PixelSize {
        width: 1920,
        height: 1080,
    };

    fn size(within: Option<(u32, u32)>, handing: Handing) -> Result<(u32, u32), Refusal> {
        let within = within.map(|(width, height)| Room { width, height });
        size_of(HD, within, handing).map(|size| (size.width, size.height))
    }

    #[test]
    fn a_picture_fits_its_room_and_the_limit() {
        let bytes = Handing::Bytes { side: 1280 };
        assert_eq!(size(None, Handing::Texture), Ok((1920, 1080)));
        assert_eq!(size(None, bytes), Ok((1280, 720)), "предел поджимает сам");
        assert_eq!(size(Some((640, 640)), bytes), Ok((640, 360)));
        assert_eq!(size(Some((1, 1)), bytes), Ok((1, 1)));
        let refused = size(Some((1920, 1080)), bytes).unwrap_err();
        assert_eq!(refused.reason.as_deref(), Some(reasons::PICTURE_TOO_LARGE));
        assert_eq!(refused.details["most"], 1280);
        assert_eq!(size(Some((3840, 2160)), Handing::Texture), Ok((3840, 2160)));
        assert!(size(Some((u32::MAX, u32::MAX)), Handing::Texture).is_err());
    }
}
