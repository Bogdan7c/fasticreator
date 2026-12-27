//! Клип-маска: кто кого вырезает и что с этим делают правки монтажа.
use super::{Clip, ClipContent, ClipOpError, EditOutcome, Project, belongs::has_lost_pieces};
use crate::model::{
    ids::ClipId,
    matte::{Matte, MatteReading},
};
use std::collections::HashSet;

impl Clip {
    /// Чьей картинкой клип вырезан. `None` — виден сам по себе.
    pub fn matte(&self) -> Option<&Matte> {
        self.matte.as_ref()
    }

    /// Может ли картинка клипа быть маской: у группы и слоя эффектов своей нет.
    pub fn has_picture(&self) -> bool {
        self.has_place() && !self.is_group() && !self.is_force()
    }

    /// Что в картинке этого клипа удобнее считать формой.
    pub fn usual_reading(&self) -> MatteReading {
        match self.content {
            ClipContent::Media(_) => MatteReading::Brightness,
            _ => MatteReading::Shape,
        }
    }

    fn is_cut_by(&self, source: ClipId) -> bool {
        let matte = self.matte.as_ref();
        matte.is_some_and(|matte| matte.pieces.contains(&source))
    }
}

impl Project {
    /// Клипы, картинкой которых можно вырезать `clip`: видны с ним в одно время. Ближайший сверху —
    /// первый: обычно маску кладут прямо над клипом.
    pub fn mattes_for(&self, clip: ClipId) -> Vec<&Clip> {
        let Some((height, own)) = self.placed_picture(clip) else {
            return Vec::new();
        };
        let tracks = self.tracks().iter().enumerate();
        let mut found: Vec<(usize, &Clip)> = tracks
            .flat_map(|(track, clips)| clips.clips().iter().map(move |clip| (track, clip)))
            .filter(|(_, other)| other.has_picture() && !self.is_cut_through(other.id(), clip))
            .filter(|(_, other)| other.start() < own.end() && own.start() < other.end())
            .collect();
        // Первая дорожка — верхняя.
        found.sort_by_key(|(track, _)| (*track > height, track.abs_diff(height)));
        found.into_iter().map(|(_, clip)| clip).collect()
    }

    /// Клип, который эта картинка вырезала бы, окажись она маской: первый под ней, видный с ней в одно
    /// время.
    pub fn clip_under(&self, source: ClipId) -> Option<&Clip> {
        let (height, own) = self.placed_picture(source)?;
        if !own.has_picture() {
            return None;
        }
        let below = self.tracks().iter().skip(height + 1);
        below.flat_map(|track| track.clips()).find(|clip| {
            let is_together = clip.start() < own.end() && own.start() < clip.end();
            is_together && clip.accepts_masks() && !self.is_cut_through(source, clip.id())
        })
    }

    /// Клипы, для которых этот — маска.
    pub fn cut_by(&self, source: ClipId) -> Vec<&Clip> {
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        clips.filter(|clip| clip.is_cut_by(source)).collect()
    }

    /// Клипы, которые нужны только своей формой: сами они не видны.
    pub fn hidden_mattes(&self) -> HashSet<ClipId> {
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        Matte::hidden_sources(clips.filter_map(Clip::matte))
    }

    fn placed_picture(&self, clip: ClipId) -> Option<(usize, &Clip)> {
        let mut tracks = self.tracks().iter().enumerate();
        tracks.find_map(|(height, track)| Some((height, track.clip(clip)?)))
    }

    /// Вырезан ли `clip` картинкой `source` — сам или через другие маски. Такой маски ему уже не дать:
    /// вышел бы круг.
    fn is_cut_through(&self, clip: ClipId, source: ClipId) -> bool {
        let mut waiting = vec![clip];
        let mut seen = Vec::new();
        while let Some(next) = waiting.pop() {
            if next == source {
                return true;
            }
            if seen.contains(&next) {
                continue;
            }
            seen.push(next);
            let matte = self.clip(next).and_then(Clip::matte);
            waiting.extend(matte.into_iter().flat_map(|matte| &matte.pieces));
        }
        false
    }

    /// Вырезает клип картинкой другого или, без неё, показывает его целиком.
    pub(crate) fn set_clip_matte(
        &mut self,
        clip: ClipId,
        matte: Option<Matte>,
    ) -> Result<EditOutcome, ClipOpError> {
        let known = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        let is_new = |piece: &ClipId| !known.is_cut_by(*piece);
        let fits = |piece: &ClipId| {
            let source = self.clip(*piece);
            source.is_some_and(Clip::has_picture) && !self.is_cut_through(*piece, clip)
        };
        if let Some(matte) = &matte {
            let mut added = matte.pieces.iter().filter(|piece| is_new(piece));
            if matte.pieces.is_empty() || !known.accepts_masks() || !added.all(fits) {
                return Err(ClipOpError::MatteRejected);
            }
        }
        let clip = self.editable_clip_mut(clip)?;
        let is_changed = clip.matte != matte;
        clip.matte = matte;
        Ok(EditOutcome::of(is_changed))
    }

    /// Все картинки, без которых названные клипы выглядели бы иначе, вместе с ними самими.
    pub(super) fn with_mattes(&self, clips: &[ClipId]) -> Vec<ClipId> {
        let mut all = clips.to_vec();
        let mut next = 0;
        while let Some(clip) = all.get(next).copied() {
            next += 1;
            let clip = self.clip(clip);
            let matte = clip.and_then(Clip::matte).into_iter();
            // Фигура, по которой стоят копии, нужна им не меньше маски.
            let guide = clip.and_then(Clip::copies).into_iter();
            let guide = guide.flat_map(|copies| copies.guide());
            for piece in matte.flat_map(|matte| &matte.pieces).chain(guide) {
                if !all.contains(piece) {
                    all.push(*piece);
                }
            }
        }
        all
    }

    /// Вместо ушедших картинок клипы вырезает то, что заняло их место.
    pub(super) fn replace_mattes(&mut self, gone: &[ClipId], instead: &[ClipId]) {
        let pictures: Vec<ClipId> = instead
            .iter()
            .copied()
            .filter(|id| self.clip(*id).is_some_and(Clip::has_picture))
            .collect();
        for clip in self.clips_where(|clip| clip.matte.is_some()) {
            let is_cut_by_gone = clip
                .matte
                .as_ref()
                .is_some_and(|matte| matte.pieces.iter().any(|piece| gone.contains(piece)));
            // Клип, который сам пришёл на это место, собой не вырезают.
            if is_cut_by_gone
                && !pictures.contains(&clip.id)
                && let Some(matte) = &mut clip.matte
            {
                matte.pieces.retain(|piece| !gone.contains(piece));
                matte.pieces.extend(&pictures);
            }
        }
    }

    /// Клип разрезали: вырезают теперь обе половины, каждая в своё время.
    pub(super) fn share_mattes(&mut self, left: ClipId, right: ClipId) {
        for clip in self.clips_where(|clip| clip.matte.is_some()) {
            if let Some(matte) = &mut clip.matte
                && matte.pieces.contains(&left)
            {
                matte.pieces.push(right);
            }
        }
    }

    /// Забывает маски, которых рядом больше нет, и разрывает круги: в файле бывает что угодно.
    pub(super) fn drop_lost_mattes(&mut self) {
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        let known: Vec<ClipId> = clips
            .filter(|clip| clip.has_picture())
            .map(Clip::id)
            .collect();
        let has_lost = |clip: &Clip| {
            let matte = clip.matte.as_ref();
            matte.is_some_and(|matte| has_lost_pieces(&matte.pieces, &known))
        };
        for clip in self.clips_where(has_lost) {
            if let Some(matte) = &mut clip.matte {
                matte.pieces.retain(|piece| known.contains(piece));
                if matte.pieces.is_empty() {
                    clip.matte = None;
                }
            }
        }
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        let cut = clips.filter(|clip| clip.matte.is_some()).map(Clip::id);
        for id in cut.collect::<Vec<_>>() {
            let pieces = self.clip(id).and_then(Clip::matte);
            let pieces = pieces.map(|matte| matte.pieces.clone()).unwrap_or_default();
            if pieces.iter().any(|piece| self.is_cut_through(*piece, id))
                && let Some(clip) = self.clip_mut(id)
            {
                clip.matte = None;
            }
        }
    }
}

impl Clip {
    /// Клип скопировали вместе с маской: копию вырезает копия.
    pub(super) fn move_matte(&mut self, copy_of: impl Fn(ClipId) -> Option<ClipId>) {
        if let Some(matte) = &mut self.matte {
            let copies: Vec<ClipId> = matte.pieces.iter().copied().filter_map(copy_of).collect();
            if !copies.is_empty() {
                matte.pieces = copies;
            }
        }
    }
}

#[cfg(test)]
#[path = "mattes_tests.rs"]
mod tests;
