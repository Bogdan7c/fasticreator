//! Кого слышно в монтаже, когда часть дорожек слушают отдельно.
//!
//! Одно правило у предпросмотра, экспорта, картинки в окне и ответов клиентам. Считают то, есть ли чему звучать, а не насколько громко:
//! убранная до нуля громкость — решение того, кто сводит звук, и соло на такой дорожке остаётся соло.
use super::{Clip, ClipContent, ClipMotion, Project, SequenceId, Track, TrackKind};
use crate::model::{ids::CompoundId, time::Time};
use std::collections::BTreeMap;

/// Кусок составного клипа, который слышно снаружи: остальное обрезано. `None` — монтаж слышно целиком.
type Heard = Option<(Time, Time)>;

/// Куски, в которые уже заглянули, и есть ли в них чему звучать: одинаковых в монтаже бывает много.
type Known = BTreeMap<(CompoundId, Heard), bool>;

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
        on_solo.any(|track| self.holds_sound(track, None, known))
    }

    /// Есть ли на этом куске дорожки чему звучать. Нечему — если клипов там нет, все они выключены, это одни слои или составные, в которых
    /// звучать тоже нечему.
    fn holds_sound(&self, track: &Track, heard: Heard, known: &mut Known) -> bool {
        let mut clips = track.clips.iter();
        clips.any(|clip| clip.enabled() && self.is_heard(clip, heard, known))
    }

    fn is_heard(&self, clip: &Clip, heard: Heard, known: &mut Known) -> bool {
        let (start, end) = (clip.start(), clip.end());
        let (from, until) = heard.map_or((start, end), |(from, until)| {
            (from.max(start), until.min(end))
        });
        // У стоп-кадра время стоит, и звука в нём нет.
        if clip.is_adjustment() || clip.motion() == ClipMotion::Hold || until <= from {
            return false;
        }
        let ClipContent::Compound(compound) = clip.content() else {
            return true;
        };
        // Назад клип идёт с конца содержимого к началу.
        let [one, other] = [from, until].map(|at| clip.source_time_at(at));
        let shown = Some((one.min(other), one.max(other)));
        if let Some(is_heard) = known.get(&(*compound, shown)) {
            return *is_heard;
        }
        let is_heard = self.sounds_inside(*compound, shown, known);
        known.insert((*compound, shown), is_heard);
        is_heard
    }

    /// Внутри действуют те же правила: и выключенная дорожка, и соло соседней. Соло там решает весь монтаж графики, а не показанный кусок:
    /// от того, как её обрезали снаружи, внутри ничего не меняется.
    fn sounds_inside(&self, compound: CompoundId, shown: Heard, known: &mut Known) -> bool {
        let Some(montage) = self.montage(SequenceId::Compound(compound)) else {
            return false;
        };
        let tracks = montage.tracks();
        let has_solo = self.has_solo(tracks, known);
        let audio = tracks.iter().filter(|track| track.kind == TrackKind::Audio);
        let mut open = audio.filter(|track| !track.muted && (track.mix.solo || !has_solo));
        open.any(|track| self.holds_sound(track, shown, known))
    }
}
