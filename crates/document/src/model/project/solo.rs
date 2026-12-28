//! Кого слышно в монтаже, когда часть дорожек слушают отдельно.
//!
//! Одно правило у предпросмотра, экспорта, картинки в окне и ответов клиентам. Считают то, есть ли чему звучать, а не насколько громко:
//! убранная до нуля громкость — решение того, кто сводит звук, и соло на такой дорожке остаётся соло.
use super::{Clip, ClipContent, Project, SequenceId, Track, TrackKind};
use crate::model::ids::CompoundId;
use std::collections::BTreeMap;

/// Составные клипы, в которые уже заглянули, и есть ли в них чему звучать: один и тот же бывает в монтаже много раз.
type Known = BTreeMap<CompoundId, bool>;

impl Project {
    /// Молчат ли клипы дорожки среди соседей `tracks` по монтажу: она выключена сама или слышно только соло других. Слои эффектов соло
    /// не выключает: они меняют и тот звук, который слушают.
    pub fn is_silenced(&self, track: &Track, tracks: &[Track]) -> bool {
        track.muted || (!track.mix.solo && self.has_solo(tracks, &mut Known::new()))
    }

    /// Влияет ли дорожка на общий звук: её клипы слышны или её слои меняют чужие.
    pub fn shapes_sound(&self, track: &Track, tracks: &[Track]) -> bool {
        !self.is_silenced(track, tracks) || (!track.muted && track.holds_only_layers())
    }

    /// Слушают ли из всего монтажа только часть. Отметка «соло» на дорожке, где звучать нечему, ждёт звука и никого не глушит: иначе
    /// ролик замолчал бы целиком.
    fn has_solo(&self, tracks: &[Track], known: &mut Known) -> bool {
        let mut on_solo = tracks.iter().filter(|track| track.mix.solo);
        on_solo.any(|track| self.holds_sound(track, known))
    }

    /// Есть ли на дорожке чему звучать. Нечему — если на ней нет клипов, все они выключены, это одни слои или составные, внутри которых
    /// звучать тоже нечему.
    fn holds_sound(&self, track: &Track, known: &mut Known) -> bool {
        let mut clips = track.clips.iter();
        clips.any(|clip| clip.enabled() && self.is_heard(clip, known))
    }

    fn is_heard(&self, clip: &Clip, known: &mut Known) -> bool {
        if clip.is_adjustment() {
            return false;
        }
        let ClipContent::Compound(compound) = clip.content() else {
            return true;
        };
        if let Some(is_heard) = known.get(compound) {
            return *is_heard;
        }
        let is_heard = self.sounds_inside(*compound, known);
        known.insert(*compound, is_heard);
        is_heard
    }

    /// Внутри действуют те же правила: и выключенная дорожка, и соло соседней.
    fn sounds_inside(&self, compound: CompoundId, known: &mut Known) -> bool {
        let Some(montage) = self.montage(SequenceId::Compound(compound)) else {
            return false;
        };
        let tracks = montage.tracks();
        let has_solo = self.has_solo(tracks, known);
        let audio = tracks.iter().filter(|track| track.kind == TrackKind::Audio);
        let mut open = audio.filter(|track| !track.muted && (track.mix.solo || !has_solo));
        open.any(|track| self.holds_sound(track, known))
    }
}
