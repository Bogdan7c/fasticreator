//! Сколько памяти снимок документа держит сам, не деля её с соседним снимком.
//!
//! Обход идёт только по разным указателям: одинаковая часть лежит в памяти один раз.
use super::{
    Clip, ClipContent, MontageView, Project, Track, compound::Compounds, parts, writing::Earlier,
};
use crate::model::weight::{Weight, weighs, whole};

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
            Self::Media(_)
            | Self::Matter
            | Self::Adjustment
            | Self::Group { .. }
            | Self::Force
            | Self::Compound(_) => 0,
        }
    }
}

impl Clip {
    pub(super) fn weight(&self) -> usize {
        POINTER + whole(&**self)
    }
}

impl Track {
    fn weight_apart(&self, row: usize, earlier: &Earlier<'_>) -> usize {
        if earlier
            .track(row, self.id)
            .is_some_and(|known| known.is_same(self))
        {
            return 0;
        }
        let list = self.clips.capacity() * size_of::<Clip>();
        let clips = self.clips.iter().enumerate();
        let own = clips.filter(|(place, clip)| {
            let known = earlier.clip(row, *place, clip);
            !known.is_some_and(|known| known.is_same(clip))
        });
        POINTER + whole(&**self) + list + own.map(|(_, clip)| clip.weight()).sum::<usize>()
    }
}

impl MontageView<'_> {
    fn weight_apart(&self, other: Option<&Self>) -> usize {
        if other.is_some_and(|other| self.is_same(other)) {
            return 0;
        }
        let earlier = Earlier::new(other.map_or(&[], |other| other.tracks()));
        let tracks = self.tracks().iter().enumerate();
        let tracks = tracks.map(|(row, track)| track.weight_apart(row, &earlier));
        let list = size_of_val(self.tracks());
        POINTER + list + tracks.sum::<usize>() + self.lists_apart(other)
    }
}

impl Project {
    /// Байты частей, которых у `other` нет.
    pub(crate) fn weight_apart(&self, other: &Self) -> usize {
        let montages = self
            .sequences()
            .map(|(sequence, montage)| montage.weight_apart(other.montage(sequence).as_ref()));
        size_of::<Self>()
            + montages.sum::<usize>()
            + Compounds::weight_apart(&self.compounds, &other.compounds)
            + self.media.weight_apart(&other.media)
            + self.formats.weight()
            + self.speech_fixes.weight_apart(&other.speech_fixes)
            + self.objects.weight_apart(&other.objects)
            + self.tables.weight_apart(&other.tables)
    }

    /// Байты всего документа.
    pub(crate) fn weight(&self) -> usize {
        // С пустым документом нет ни одной общей части.
        self.weight_apart(&Self::new(self.settings))
    }
}
