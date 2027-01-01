//! Поля клипа и дорожки. Снаружи видны [`super::Clip`] и [`super::Track`] — указатели на них.
//!
//! Имена структур те же, что у указателей: отладочный вид клипа входит в отпечаток закреплённой физики, и файлы
//! рядом с проектами людей перестали бы находиться.
use super::{
    ClipContent, ClipEnds, ClipFades, ClipMotion, TrackKind, clip_intervals::ClipIntervals,
};
use crate::model::{
    belonging::Belonging,
    beside::Beside,
    clip_style::ClipStyle,
    copies::Copies,
    creative::EffectStack,
    difference::compares,
    frame_place::FramePlaces,
    ids::{ClipId, LinkGroupId, TrackId},
    keyframe::ClipKeyframes,
    mask::MaskStack,
    matte::Matte,
    media::MediaKind,
    motion::ClipMotions,
    motion_blur::ClipBlur,
    outside::OutsideChoices,
    physics::Physics,
    pins::Pins,
    repaint::Repaint,
    sound_care::VoiceCare,
    sound_mix::TrackMix,
    speed_curve::{SpeedCurve, SpeedRendering},
    steadiness::Steadiness,
    text::TextPresentation,
    time::{Time, TimeRange},
    tracking::Follow,
};

#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    // Устойчивый идентификатор: не меняется при разрезе, перемещении и сохранении.
    pub(in crate::model::project) id: ClipId,
    // Человекочитаемая подпись клипа.
    pub(in crate::model::project) name: String,
    // На что ссылается клип: медиаисточник или собственный текст.
    pub(in crate::model::project) content: ClipContent,
    // Назначение и минимальный стиль text-клипа. Media не держит фиктивный текстовый стиль.
    pub(in crate::model::project) text_presentation: Option<Box<TextPresentation>>,
    // Поток источника, который берёт клип: кадры или звук.
    pub(in crate::model::project) stream: MediaKind,
    // Диапазон клипа на таймлайне.
    pub(in crate::model::project) timeline: TimeRange,
    // Точка входа в содержимое.
    pub(in crate::model::project) source_start: Time,
    /// Скорость, привязанная к моментам материала.
    pub(in crate::model::project) speed: SpeedCurve,
    /// Как показывать и озвучивать необычную скорость.
    pub(in crate::model::project) speed_rendering: SpeedRendering,
    /// Направление хода по материалу.
    pub(in crate::model::project) motion: ClipMotion,
    /// Участвует ли клип в готовом монтаже.
    pub(in crate::model::project) enabled: bool,
    /// Плавное появление и исчезновение.
    pub(in crate::model::project) fades: ClipFades,
    /// Движения картинки без ключей.
    pub(in crate::model::project) motions: ClipMotions,
    /// Держатся ли ключи появления и ухода за края клипа.
    pub(in crate::model::project) ends: ClipEnds,
    /// Смазан ли клип, когда он движется по кадру.
    pub(in crate::model::project) blur: ClipBlur,
    pub(in crate::model::project) voice_care: VoiceCare,
    // Внешний вид клипа, который крутит инспектор.
    pub(in crate::model::project) style: ClipStyle,
    // Анимируемые значения поверх постоянного style; время ключей всегда clip-local.
    pub(in crate::model::project) keyframes: ClipKeyframes,
    // Сохранённые instances эффектов и фильтров в порядке применения.
    pub(in crate::model::project) effects: EffectStack,
    /// Какая часть клипа видна; у слоя эффектов — где он действует.
    pub(in crate::model::project) masks: MaskStack,
    /// Форма для других: на неё садятся частицы и за неё уходят. Самого клипа не режет.
    pub(in crate::model::project) silhouette: MaskStack,
    /// Предмет, за которым клип едет.
    pub(in crate::model::project) follow: Option<Follow>,
    /// Клип, вместе с которым этот едет, растёт и поворачивается.
    pub(in crate::model::project) belonging: Option<Belonging>,
    /// За кем клип стоит в ряду или столбике.
    pub(in crate::model::project) beside: Option<Beside>,
    /// Чьей картинкой клип вырезан.
    pub(in crate::model::project) matte: Option<Matte>,
    /// Точки, приколотые к картинке. Пусто у всех, кому гнуться незачем.
    pub(in crate::model::project) pins: Pins,
    /// Клип, повторённый много раз. `None` — он один.
    pub(in crate::model::project) copies: Option<Copies>,
    /// Как клип участвует в физике. `None` — никак.
    pub(in crate::model::project) physics: Option<Physics>,
    /// Новые цвета графики. Пусто у всех, кроме составных клипов.
    pub(in crate::model::project) repaint: Repaint,
    /// Что эта копия графики поменяла у себя. Пусто у всех, кроме составных клипов.
    pub(in crate::model::project) outside: OutsideChoices,
    /// Длина собственного содержимого, если копию графики растянули или сжали.
    pub(in crate::model::project) content_length: Option<Time>,
    /// Как убирать тряску камеры. `None` — картинка остаётся как снята.
    pub(in crate::model::project) steadiness: Option<Steadiness>,
    /// Своё место в других форматах кадра.
    pub(in crate::model::project) frames: FramePlaces,
    // Связь с другими экземплярами того же материала.
    //
    // Связь — это явная метка группы, а не «сосед по дорожке»: видео и его звук лежат
    // на разных дорожках и всё равно обязаны двигаться вместе. Клип без связи —
    // обычный независимый клип.
    pub(in crate::model::project) link: Option<LinkGroupId>,
}

essence::essence! {
    struct Clip {
        id, content, text_presentation, stream, timeline, source_start, speed, speed_rendering,
        motion, enabled, fades, motions, ends, blur, style, keyframes, effects, masks, silhouette,
        follow, belonging, beside, matte, pins, copies, physics, repaint, outside, content_length,
        steadiness, frames,
    }
    apart {
        name: "подпись человека",
        voice_care: "это звук",
        link: "кто с кем двигается при правке",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    // Устойчивый идентификатор дорожки.
    pub(in crate::model::project) id: TrackId,
    // Тип дорожки определяет высоту и цвет.
    pub(in crate::model::project) kind: TrackKind,
    // Подпись дорожки, например "V1" или "A1".
    pub(in crate::model::project) name: String,
    // Клипы в порядке возрастания начала на таймлайне.
    pub(in crate::model::project) clips: Vec<super::Clip>,
    // Ленивый индекс сбрасывается владельцем при изменении состава или геометрии клипов.
    pub(in crate::model::project) clip_intervals: ClipIntervals,
    // Видна ли дорожка (глаз в заголовке).
    pub(in crate::model::project) visible: bool,
    // Заблокирована ли дорожка (замок в заголовке).
    pub(in crate::model::project) locked: bool,
    // Приглушена ли дорожка (только для аудио).
    pub(in crate::model::project) muted: bool,
    /// Громкость, баланс и соло. У дорожек без звука всегда обычные.
    pub(in crate::model::project) mix: TrackMix,
    pub(in crate::model::project) effects: EffectStack,
}

compares!(Clip {
    name,
    text_presentation,
    stream,
    timeline,
    source_start,
    speed,
    speed_rendering,
    motion,
    enabled,
    fades,
    motions,
    ends,
    blur,
    voice_care,
    follow,
    belonging,
    beside,
    matte,
    physics,
    repaint,
    outside,
    content_length,
    steadiness,
    link;
    // Вид, ключи и содержимое называются по ручкам; эффекты, маски, булавки, зоны и силы — объекты со своими номерами;
    // своё в других форматах названо вместе с форматом.
    id, style, keyframes, content, effects, masks, silhouette, pins, copies, frames
});

compares!(Track {
    kind, name, visible, locked, muted, mix;
    id, clips, clip_intervals, effects
});
