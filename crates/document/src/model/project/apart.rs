//! Сколько памяти снимок документа держит сам, не деля её с соседним снимком.
//!
//! Обход идёт только по разным указателям: одинаковая часть лежит в памяти один раз.
use super::{
    Clip, ClipContent, MontageView, Project, Track, compound::Compounds, parts, writing::Earlier,
};
use crate::model::{
    labour,
    weight::{Own, PartsApart, SharedPart, Weight, weighs, whole},
};
use std::sync::Arc;

/// Указатель и счётчики его владельцев у каждой общей части.
const POINTER: usize = 3 * size_of::<usize>();

weighs!(parts::Clip {
    heap: [
        name,
        content,
        text_presentation,
        speed,
        motions,
        keyframes,
        effects,
        masks,
        silhouette,
        belonging,
        beside,
        matte,
        pins,
        copies,
        physics,
        repaint,
        outside,
        frames,
        style
    ],
    lists: [],
    plain: [
        id,
        stream,
        timeline,
        source_start,
        speed_rendering,
        motion,
        enabled,
        fades,
        ends,
        blur,
        voice_care,
        follow,
        content_length,
        steadiness,
        link
    ],
    shared: [],
});

weighs!(parts::Track {
    heap: [name, effects],
    lists: [],
    plain: [id, kind, visible, locked, muted, mix],
    // Клипы считаются по одному: у соседнего снимка они чаще всего те же самые.
    shared: [clips, clip_intervals],
});

impl Weight for ClipContent {
    fn heap(&self) -> usize {
        match self {
            Self::Text { text } => text.heap(),
            Self::Shape(shape) => shape.heap(),
            Self::Simulation(simulation) => simulation.heap(),
            Self::Instrument(performance) => performance.heap(),
            Self::Media(_)
            | Self::Matter
            | Self::Adjustment
            | Self::Group { .. }
            | Self::Force
            | Self::Compound(_) => 0,
        }
    }

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        match self {
            Self::Shape(shape) => shape.note_shared(found),
            Self::Simulation(simulation) => simulation.note_shared(found),
            _ => {}
        }
    }
}

/// Клип в чужом списке — указатель на общую часть.
impl Weight for Clip {
    fn heap(&self) -> usize {
        0
    }

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        found.push(SharedPart::new(&**self, self.weight()));
        (**self).note_shared(found);
    }
}

impl Clip {
    fn weight(&self) -> usize {
        POINTER + whole(&**self)
    }

    /// Вес клипа, если он не тот же самый, что `known` у соседа.
    pub(super) fn weight_against(&self, known: Option<&Self>, parts: &mut PartsApart) -> usize {
        if known.is_some_and(|known| known.is_same(self)) {
            return 0;
        }
        parts.compare(&**self, known.map(|known| &**known));
        self.weight()
    }
}

impl Track {
    fn weight_apart(&self, row: usize, earlier: &Earlier<'_>, parts: &mut PartsApart) -> usize {
        let known = earlier.track(row, self.id);
        if known.is_some_and(|known| known.is_same(self)) {
            return 0;
        }
        parts.compare(&**self, known.map(|known| &**known));
        let list = self.clips.capacity() * size_of::<Clip>();
        let clips = self.clips.iter().enumerate();
        let own =
            clips.map(|(place, clip)| clip.weight_against(earlier.clip(row, place, clip), parts));
        POINTER + whole(&**self) + list + own.sum::<usize>()
    }
}

impl MontageView<'_> {
    fn weight_apart(&self, other: Option<&Self>, parts: &mut PartsApart) -> usize {
        if other.is_some_and(|other| self.is_same(other)) {
            return 0;
        }
        let earlier = Earlier::new(other.map_or(&[], |other| other.tracks()));
        let tracks = self.tracks().iter().enumerate();
        let tracks = tracks.map(|(row, track)| track.weight_apart(row, &earlier, parts));
        let list = size_of_val(self.tracks());
        POINTER + list + tracks.sum::<usize>() + self.lists_apart(other)
    }
}

impl Project {
    /// Всё, чего у `other` нет.
    pub(crate) fn weight_apart(&self, other: &Self) -> Own {
        labour::note();
        let mut parts = PartsApart::default();
        let montages = self.sequences().map(|(sequence, montage)| {
            montage.weight_apart(other.montage(sequence).as_ref(), &mut parts)
        });
        let montages: usize = montages.sum();
        let bytes = size_of::<Self>()
            + montages
            + Compounds::weight_apart(&self.compounds, &other.compounds, &mut parts)
            + self.media.weight_apart(&other.media, &mut parts)
            + self.formats.weight()
            + self.speech_fixes.weight_apart(&other.speech_fixes)
            + self.objects.weight_apart(&other.objects)
            + self.tables.weight_apart(&other.tables)
            + self.band.weight_apart(&other.band, &mut parts)
            + self.music_apart(other);
        Own {
            bytes,
            parts: parts.finish(|| other.shared_parts()),
        }
    }

    fn music_apart(&self, other: &Self) -> usize {
        if Arc::ptr_eq(&self.music, &other.music) {
            return 0;
        }
        whole(&*self.music)
    }

    /// Все общие части документа, в том числе повторённые.
    fn shared_parts(&self) -> Vec<SharedPart> {
        let mut found = Vec::new();
        for (_, montage) in self.sequences() {
            for track in montage.tracks() {
                (**track).note_shared(&mut found);
            }
            montage
                .clips()
                .for_each(|clip| (**clip).note_shared(&mut found));
        }
        self.look_clips()
            .for_each(|clip| (**clip).note_shared(&mut found));
        for source in self.media_sources() {
            (**source).note_shared(&mut found);
        }
        self.band.note_shared(&mut found);
        found
    }

    /// Вес всего документа.
    pub(crate) fn weight(&self) -> Own {
        // С пустым документом нет ни одной общей части.
        self.weight_apart(&Self::new(self.settings))
    }
}
