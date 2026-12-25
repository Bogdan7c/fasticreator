//! Другая картинка на том же месте: у каждой копии графики на карточке своё фото.
//!
//! Место на экране остаётся прежним, а новая картинка закрывает его целиком: лишнее по краям
//! обрезается. Так человеку не приходится подгонять размер у каждой копии.
use super::{ClipContent, Project};
use crate::model::{
    clip_style::CropInsets,
    ids::{ClipId, MediaId},
    keyframe::StyleParameter,
    mask::MaskVector,
    media::{MediaKind, MediaSource},
    pins::Pins,
    project::Clip,
    settings::FrameSize,
    time::Time,
};

const CROPS: [StyleParameter; 4] = [
    StyleParameter::CropLeft,
    StyleParameter::CropRight,
    StyleParameter::CropTop,
    StyleParameter::CropBottom,
];
const SCALES: [StyleParameter; 2] = [StyleParameter::Scale, StyleParameter::ScaleY];

impl Project {
    /// Ставит картинку `media` на место той, что показывает клип открытого монтажа. Файла без картинки
    /// или пропавшего на этом месте не бывает: остаётся прежняя.
    pub(super) fn swap_picture(&mut self, clip: ClipId, media: MediaId) {
        let frame = self.settings().frame_size();
        let Some(known) = self.clip(clip) else {
            return;
        };
        let before = known.media_source().and_then(|own| self.picture_size(own));
        let after = self.picture_size(media);
        let own = known.media_source().and_then(|own| self.media_source(own));
        let is_named_after_file = own.is_some_and(|own| own.name() == known.name);
        let source = self.media_source(media).cloned();
        let source = source.filter(|source| source.streams().has(MediaKind::Video));
        let mut clips = self.tracks.iter_mut().flat_map(|track| &mut track.clips);
        let clip = clips.find(|known| known.id() == clip);
        let (Some(clip), Some(source)) = (clip, source) else {
            return;
        };
        clip.content = ClipContent::Media(media);
        // Имя, которое дал человек, остаётся.
        if is_named_after_file {
            source.name().clone_into(&mut clip.name);
        }
        clip.start_within(&source);
        clip.forget_footage();
        if let Some((before, after)) = before.zip(after) {
            clip.fill_place_of(before, after, frame);
        }
    }
}

impl Clip {
    /// Видео короче прежнего начинается раньше, чтобы его хватило на весь клип. Не хватило и так —
    /// стоит его последний кадр.
    fn start_within(&mut self, source: &MediaSource) {
        let needed = self.source_range();
        let length = needed.end().ticks() - needed.start().ticks();
        let latest = (source.duration().ticks() - length).max(0);
        let is_free = source.is_still() || self.source_start.ticks() <= latest;
        if !is_free {
            self.source_start = Time::from_ticks(latest);
        }
    }

    /// Предметы, булавки и тряска принадлежали прежнему файлу.
    fn forget_footage(&mut self) {
        self.follow = None;
        self.steadiness = None;
        self.pins = Pins::default();
        for stack in self.mask_stacks_mut() {
            stack.forget_footage();
        }
    }

    /// Увеличивает картинку и обрезает её по месту, которое занимала прежняя. `before` и `after` —
    /// размеры картинок, вписанных в кадр.
    fn fill_place_of(&mut self, before: MaskVector, after: MaskVector, frame: FrameSize) {
        let is_cropped_by_keys = CROPS.into_iter().any(|edge| self.moves(edge.into()));
        let whole = MaskVector::new(frame.width() as f32, frame.height() as f32);
        let crop = self.style.crop();
        let across = window(before.x, whole.x, [crop.left(), crop.right()]);
        let down = window(before.y, whole.y, [crop.top(), crop.bottom()]);
        let growth = (across.length / after.x).max(down.length / after.y);
        // Обрезанное до нуля место ничем не закрыть.
        if !growth.is_finite() || growth <= 0.0 {
            return;
        }
        // Место было не обязательно по середине картинки, а новая картинка встаёт серединой именно туда.
        let middle = MaskVector::new(across.middle, down.middle);
        self.grow(growth);
        let pivot = self.style.pivot;
        self.style.pivot = pivot.minus(middle).times(1.0 / growth);
        // Точка вращения на экране не двигалась, а место клипа отсчитывают без неё.
        self.shift_place(pivot.minus(self.style.pivot));
        self.change_mask_animation(|mask| mask.stay_on_grown_clip(middle, growth));
        if !is_cropped_by_keys {
            let kept = |place: Window, whole: f32| (1.0 - place.length / growth / whole) / 2.0;
            let [x, y] = [kept(across, whole.x), kept(down, whole.y)];
            self.style.set_crop(CropInsets::new(x, x, y, y));
        }
    }

    /// Увеличивает клип, а его точку вращения оставляет там же на картинке.
    pub(super) fn grow_on_the_spot(&mut self, times: f32) {
        if !times.is_finite() || times <= 0.0 {
            return;
        }
        self.grow(times);
        let pivot = self.style.pivot;
        self.style.pivot = pivot.times(1.0 / times);
        self.shift_place(pivot.minus(self.style.pivot));
    }

    /// Увеличивает клип во столько раз вместе с ключами масштаба.
    fn grow(&mut self, times: f32) {
        for parameter in SCALES {
            let grown = parameter.read(&self.style) * times;
            if parameter == StyleParameter::Scale || !self.style.uniform_scale {
                parameter.write(&mut self.style, grown);
            }
            if let Some(track) = self.keyframes.track(parameter) {
                let grown = track.with_values(|key| key.value * times);
                self.keyframes.numbers_mut().replace(parameter, grown);
            }
        }
    }
}

/// Видимая часть картинки по одной оси, от её середины.
#[derive(Clone, Copy)]
struct Window {
    middle: f32,
    length: f32,
}

/// Обрезка отсчитывается от краёв кадра, а картинка бывает уже него.
fn window(picture: f32, frame: f32, [before, after]: [f32; 2]) -> Window {
    let start = (-picture / 2.0).max(frame * (before - 0.5));
    let end = (picture / 2.0).min(frame * (0.5 - after));
    Window {
        middle: (start + end) / 2.0,
        length: (end - start).max(0.0),
    }
}
