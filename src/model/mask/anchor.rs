//! Смена привязки: маска остаётся на том же месте экрана, меняется только начало отсчёта.
use std::collections::BTreeMap;

use super::{Mask, MaskAnchor, MaskKeyframes, MaskParameter, MaskPlane, MaskValues, MaskVector};
use crate::model::{clip_style::ClipStyle, keyframe::KeyframeTrack, tracking::Pose};

/// Перевод ручек маски из прежних координат в координаты новой привязки.
pub(super) struct AnchorChange {
    /// К чему маску приклеивают.
    anchor: MaskAnchor,
    /// Плоскость картинки клипа в тот момент, который сейчас на экране.
    plane: MaskPlane,
    clip_rotation: f32,
}

impl AnchorChange {
    pub fn new(anchor: MaskAnchor, clip: &ClipStyle) -> Self {
        Self {
            anchor,
            plane: MaskPlane::new(MaskAnchor::Clip, clip),
            clip_rotation: clip.rotation,
        }
    }

    /// Ключи тех же ручек: путь маски по экрану остаётся прежним.
    pub fn keys(&self, keys: &MaskKeyframes, constant: &MaskValues) -> MaskKeyframes {
        let mut tracks: BTreeMap<_, _> = keys
            .iter()
            .map(|(parameter, track)| (parameter, track.clone()))
            .collect();
        if self.clip_rotation != 0.0 {
            share_moments(&mut tracks, constant);
        }
        let values_at = |at| {
            tracks.iter().fold(*constant, |values, (parameter, track)| {
                track
                    .evaluate(at)
                    .map_or(values, |value| values.with(*parameter, value))
            })
        };
        keys.clone()
            .with_tracks(tracks.iter().map(|(parameter, track)| {
                let moved = match parameter {
                    // Форма контура записана номерами поз, а не числами на экране.
                    MaskParameter::Path => track.clone(),
                    _ => track.with_values(|key| self.values(&values_at(key.at)).get(*parameter)),
                };
                (*parameter, moved)
            }))
    }

    /// Те же место, поворот и размер на экране, но от другого начала отсчёта.
    pub fn values(&self, values: &MaskValues) -> MaskValues {
        let MaskVector { x, y } = self.plane.scale();
        // Растянутая неровно маска точно не пересчитывается: берём средний масштаб.
        let average = (x * y).sqrt();
        let place = MaskVector::new(
            values.get(MaskParameter::PositionX),
            values.get(MaskParameter::PositionY),
        );
        let (place, turn, growth) = match self.anchor {
            MaskAnchor::Frame => (
                self.plane.to_frame(place),
                self.clip_rotation,
                (x, y, average),
            ),
            MaskAnchor::Clip => {
                let growth = (1.0 / x, 1.0 / y, 1.0 / average);
                (self.plane.place_on(place), -self.clip_rotation, growth)
            }
        };
        values.moved(place, turn, growth)
    }

    /// Положение предмета, за которым едет маска, — тоже от другого начала отсчёта.
    pub fn pose(&self, pose: &Pose) -> Pose {
        match self.anchor {
            MaskAnchor::Frame => self.plane.pose_to_frame(pose),
            MaskAnchor::Clip => self.plane.pose_on(pose),
        }
    }

    /// Точка экрана или картинки — тоже от другого начала отсчёта.
    pub fn place(&self, place: MaskVector) -> MaskVector {
        match self.anchor {
            MaskAnchor::Frame => self.plane.to_frame(place),
            MaskAnchor::Clip => self.plane.place_on(place),
        }
    }
}

/// Ручки, которые измеряют размер маски.
const SIZES: [MaskParameter; 5] = [
    MaskParameter::Width,
    MaskParameter::Height,
    MaskParameter::Scale,
    MaskParameter::Feather,
    MaskParameter::Expansion,
];

impl Mask {
    /// Клип под маской вырос в `growth` раз, и его середина теперь в прежней точке `middle`. На экране
    /// маска остаётся где была, вместе со своими ключами. Стоящей в кадре маски это не касается.
    pub(in crate::model) fn stay_on_grown_clip(&mut self, middle: MaskVector, growth: f32) {
        if self.settings.anchor != MaskAnchor::Clip {
            return;
        }
        let places = [
            (MaskParameter::PositionX, middle.x),
            (MaskParameter::PositionY, middle.y),
        ];
        let sizes = SIZES.map(|size| (size, 0.0));
        for (parameter, middle) in places.into_iter().chain(sizes) {
            let stays = |value: f32| (value - middle) / growth;
            let own = stays(self.values.get(parameter));
            self.values = self.values.with(parameter, own);
            if let Some(track) = self.keyframes.track(parameter) {
                let kept = track.with_values(|key| stays(key.value));
                self.keyframes.replace(parameter, kept);
            }
        }
    }
}

impl MaskValues {
    /// Та же маска в новом месте, повёрнутая и выросшая: по ширине, по высоте и в среднем.
    pub(in crate::model) fn moved(
        &self,
        place: MaskVector,
        turn: f32,
        growth: (f32, f32, f32),
    ) -> Self {
        let grown = |parameter, factor| self.get(parameter) * factor;
        self.with(MaskParameter::PositionX, place.x)
            .with(MaskParameter::PositionY, place.y)
            .with(
                MaskParameter::Rotation,
                self.get(MaskParameter::Rotation) + turn,
            )
            .with(MaskParameter::Width, grown(MaskParameter::Width, growth.0))
            .with(
                MaskParameter::Height,
                grown(MaskParameter::Height, growth.1),
            )
            .with(MaskParameter::Scale, grown(MaskParameter::Scale, growth.2))
            .with(
                MaskParameter::Feather,
                grown(MaskParameter::Feather, growth.2),
            )
            .with(
                MaskParameter::Expansion,
                grown(MaskParameter::Expansion, growth.2),
            )
    }
}

/// Поворот смешивает X и Y, поэтому у них должны быть ключи в одни и те же моменты.
/// Если плавность X и Y разная, между ключами путь совпадёт приблизительно.
fn share_moments(tracks: &mut BTreeMap<MaskParameter, KeyframeTrack>, constant: &MaskValues) {
    const X: MaskParameter = MaskParameter::PositionX;
    const Y: MaskParameter = MaskParameter::PositionY;
    let still = |track: &KeyframeTrack, parameter| track.with_values(|_| constant.get(parameter));
    let (x, y) = match (tracks.get(&X), tracks.get(&Y)) {
        (None, None) => return,
        (Some(x), None) => (x.clone(), still(x, Y)),
        (None, Some(y)) => (still(y, X), y.clone()),
        (Some(x), Some(y)) => (x.with_moments_of(y), y.with_moments_of(x)),
    };
    tracks.extend([(X, x), (Y, y)]);
}
