//! Клипы вокруг частиц: чем нарисована каждая, на кого они садятся, за кого уходят и с кого летят.
use super::{
    dust_air::Air,
    picture::MontagePicture,
    simulations::{ClipDust, Presence},
    to_media_range,
};
use crate::{
    masks,
    model::{
        ids::ClipId,
        mask::MaskStack,
        project::{ClipContent, LaidArea},
        simulation::{MeetingKind, ParticleOrigin},
        time::Time,
    },
    plan::{particle::CardPicture, track::PlaybackClip},
};
use media_engine::timeline::{
    DustContent, DustNeighbours, Effects, Plate, VisualClip, VisualContent, VisualTrack,
};
use std::collections::HashSet;

impl MontagePicture<'_> {
    /// Частицы клипа вместе со всеми, кто им нужен.
    pub(super) fn dust(&self, clip: &PlaybackClip) -> DustContent {
        let place = clip.particle_card().map(|card| {
            let LaidArea { center, size } = card.place;
            [center.x, center.y, size.x, size.y].map(f64::from)
        });
        let Some(own) = clip.simulation() else {
            // Содержимое клипа здесь уже известно: другого пути сюда нет.
            return DustContent::new(ClipDust::new(clip, place), DustNeighbours::default());
        };
        let form = |clip: &PlaybackClip| self.form(clip);
        // Край фигуры известен и без картинки, у остальных его ищут на ней.
        let has_outline = |clip: &PlaybackClip| matches!(clip.content(), ClipContent::Shape(_));
        let looks_from_picture = {
            let mut clips = self.tracks_from_below().flat_map(|track| track.clips());
            own.origin_at(Time::ZERO) != ParticleOrigin::Hits
                && clips.any(|clip| own.source().contains(&clip.id()) && !has_outline(clip))
        };
        let neighbours = DustNeighbours {
            picture: self.card_tracks(clip),
            lands_on: self.pieces(own.met(MeetingKind::LandsOn), &form),
            // Выключенного клипа не видно, и спрятаться за него нельзя.
            hides: self.pieces(own.met(MeetingKind::GoesBehind), &|clip| {
                clip.enabled().then(|| self.form(clip)).flatten()
            }),
            born_on: if looks_from_picture {
                self.pieces(own.source(), &form)
            } else {
                Vec::new()
            },
        };
        let dust = ClipDust::new(clip, place).among(
            self.presence(own.met(MeetingKind::LandsOn)),
            looks_from_picture.then(|| self.presence(own.source())),
        );
        let dust = dust.in_air(Air::of(self.montage()));
        DustContent::new(dust, neighbours)
    }

    /// Клипы, чьи вырезанные предметы нужны физике: о них стукаются, из них льётся, их наполняют. Пока считать нечего, вырезать их незачем. Это единственный такой перечень: по нему маски вырезает
    /// служба, их же ждут экспорт и готовые кадры. Кто в физике участвует, решает её мир (`World::of`), и условия здесь те же.
    pub(super) fn felt_tracks(&self) -> Vec<VisualTrack> {
        let shown = self.tracks_from_below();
        let shown = shown.filter(|track| track.contributes_to_output());
        let mut shown = shown.flat_map(|track| track.clips());
        if !shown.any(|clip| clip.enabled() && clip.runs_physics()) {
            return Vec::new();
        }
        let poured = self.forms_of_matter();
        let tracks = self.tracks_from_below().map(|track| {
            let is_shown = track.contributes_to_output();
            let is_felt = |clip: &&PlaybackClip| {
                // Край фигуры и буквы известен и без картинки, а снятое бывает и внутри графики.
                let is_filmed = matches!(
                    clip.content(),
                    ClipContent::Media(_) | ClipContent::Compound(_)
                );
                let is_body = is_shown && clip.enabled() && clip.body_pieces().is_some();
                is_filmed && (is_body || poured.contains(&clip.id()))
            };
            VisualTrack {
                clips: track
                    .clips()
                    .iter()
                    .filter(is_felt)
                    .filter_map(|clip| self.form(clip))
                    .collect(),
                ..VisualTrack::default()
            }
        });
        tracks.filter(|track| !track.clips.is_empty()).collect()
    }

    /// Предметы, форму которых берёт вещество. Сосуд и источник оно видит и на скрытой дорожке.
    fn forms_of_matter(&self) -> HashSet<ClipId> {
        let clips = self.tracks_from_below().flat_map(|track| track.clips());
        let physics = clips.filter(|clip| clip.is_matter());
        let physics = physics.filter_map(PlaybackClip::physics);
        let grips = physics.filter_map(|own| {
            let [first, ..] = own.grips();
            first.as_ref().filter(|_| own.comes_from().needs_object())
        });
        grips.flat_map(|grip| grip.pieces.iter().copied()).collect()
    }

    /// Чем нарисована каждая частица, если картинка у неё своя.
    fn card_tracks(&self, clip: &PlaybackClip) -> Vec<VisualTrack> {
        let range = to_media_range(clip.timeline());
        match clip.particle_card().map(|card| &card.picture) {
            None => Vec::new(),
            Some(CardPicture::File(file)) => vec![VisualTrack {
                clips: self.clip(file).into_iter().collect(),
                ..VisualTrack::default()
            }],
            Some(CardPicture::Clips(pieces)) => {
                // Без чужой маски: ею могли бы оказаться сами эти частицы.
                let mut tracks = self.pieces(pieces, &|clip| {
                    clip.enabled().then(|| self.uncut_clip(clip)).flatten()
                });
                // Частицы летят и до, и после самой картинки: на краях она стоит.
                for track in &mut tracks {
                    if let Some(first) = track.clips.first_mut() {
                        first.range.start = first.range.start.min(range.start);
                    }
                    if let Some(last) = track.clips.last_mut() {
                        last.range.end = last.range.end.max(range.end);
                    }
                }
                tracks
            }
        }
    }

    /// Куски клипов на своих дорожках снизу вверх.
    fn pieces(
        &self,
        wanted: &[ClipId],
        shown: &dyn Fn(&PlaybackClip) -> Option<VisualClip>,
    ) -> Vec<VisualTrack> {
        if wanted.is_empty() {
            return Vec::new();
        }
        let tracks = self.tracks_from_below().map(|track| VisualTrack {
            clips: track
                .clips()
                .iter()
                .filter(|clip| wanted.contains(&clip.id()))
                .filter_map(shown)
                .collect(),
            ..VisualTrack::default()
        });
        tracks.filter(|track| !track.clips.is_empty()).collect()
    }

    /// Когда эти клипы стоят на таймлайне.
    fn presence(&self, wanted: &[ClipId]) -> Presence {
        let clips = self.tracks_from_below().flat_map(|track| track.clips());
        Presence::of(
            clips
                .filter(|clip| wanted.contains(&clip.id()))
                .map(PlaybackClip::timeline),
        )
    }

    /// Клип одной своей формой. Снятое не читают: форму ему дают маски, и без них её нет.
    pub(super) fn form(&self, clip: &PlaybackClip) -> Option<VisualClip> {
        let own = self.uncut_clip(clip)?;
        let effects = Effects::default();
        let ClipContent::Media(media) = clip.content() else {
            // Выдержка размазала бы края, а касаются их там, где предмет стоит сейчас.
            return Some(VisualClip {
                shutter: None,
                ..own
            });
        };
        let footage = self.materials.footage(clip);
        let is_used = |stack: &MaskStack| stack.masks().iter().any(|mask| mask.settings().enabled);
        let masks = if is_used(clip.silhouette()) {
            masks::silhouette(clip, footage)
        } else if is_used(clip.masks()) {
            masks::clip_masks(clip, footage)
        } else if self.materials.files.get(media)?.is_still {
            // Логотип или вырезанная картинка: форму даёт её прозрачность.
            return Some(VisualClip {
                shutter: None,
                ..own
            });
        } else {
            return None;
        };
        let VisualContent::Media(segment) = own.content else {
            return None;
        };
        let content = VisualContent::Plate(Plate {
            segment,
            sides: self.materials.files.get(media)?.sides?,
        });
        Some(VisualClip {
            content,
            effects,
            masks,
            shutter: None,
            blend: Default::default(),
            ..own
        })
    }
}
