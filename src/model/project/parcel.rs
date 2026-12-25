//! Посылка: один составной клип вместе со всем, что ему нужно, отдельно от проекта.
//!
//! Посылка сама по себе проект, где на главном монтаже стоит один этот клип. Её пишут в файл шаблона и
//! вливают в другой проект. Номера у неё к этому времени уже другие: сдвинуть их — дело чтения файла.
use super::{Clip, ClipOpError, GapPolicy, LinkPolicy, Project, compound::TemplateMark};
use crate::model::{
    ids::{ClipId, CompoundId, MediaId},
    media::MediaRemovalPolicy,
    project::frames::land_in,
    time::Time,
};

/// Куда и как вливают посылку.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Поставить клип в открытый монтаж.
    Place { at: Time, links: LinkPolicy },
    /// Заменить содержимое графики, которая в проекте уже есть. Клипы и всё, что у копий своё, остаются.
    Renew,
}

impl Project {
    /// Клип `clip` открытого монтажа вместе со всем, что ему нужно. Остального проекта в посылке нет.
    pub fn parcel_of(&self, clip: ClipId) -> Result<Self, ClipOpError> {
        let chosen = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        chosen.compound().ok_or(ClipOpError::CompoundExpected)?;
        let kept = self.with_partners(&[clip], LinkPolicy::PreserveLinks);
        let start = chosen.start();
        let mut parcel = self.clone();
        parcel.settings = self.settings();
        parcel.formats = Default::default();
        parcel.markers.clear();
        // Замки берегут проект, а здесь его копия.
        parcel
            .tracks
            .iter_mut()
            .for_each(|track| track.locked = false);
        let others = parcel.tracks.iter().flat_map(|track| track.clips());
        let others: Vec<ClipId> = others
            .map(Clip::id)
            .filter(|id| !kept.contains(id))
            .collect();
        // Соседи уходят обычным удалением: оно же снимает с клипа маски, родителей и ведущих.
        parcel.delete_clips(&others, GapPolicy::Keep, LinkPolicy::IgnoreLinks)?;
        parcel.transitions.clear();
        parcel.tracks.retain(|track| !track.clips.is_empty());
        for track in &mut parcel.tracks {
            track.clips = std::mem::take(&mut track.clips)
                .into_iter()
                .map(|clip| clip.shifted_by(-start.ticks()))
                .collect();
        }
        // Клип мог стоять и внутри другой графики.
        parcel.become_root();
        parcel.drop_unused();
        parcel.forget_origins();
        parcel.tie_together();
        Ok(parcel)
    }

    /// Убирает составные клипы, файлы, таблицы и предметы, без которых монтаж обходится.
    fn drop_unused(&mut self) {
        loop {
            let unused: Vec<CompoundId> = self
                .compounds()
                .iter()
                .map(|entry| entry.id())
                .filter(|id| self.clips_using_compound(*id).is_empty())
                .collect();
            // Отказать нечему: клипов у таких нет, а открыт главный монтаж.
            let removed = unused
                .iter()
                .filter(|id| self.remove_compound(**id).is_ok())
                .count();
            if removed == 0 {
                break;
            }
        }
        let sources: Vec<MediaId> = self.media_sources().iter().map(|it| it.id()).collect();
        for media in sources {
            // Занятый файл остаётся: отказ здесь и есть ответ на вопрос, нужен ли он.
            let _still_needed =
                self.remove_media_source(media, MediaRemovalPolicy::RefuseWhenInUse);
        }
        let tables: Vec<_> = self.tables.iter().map(|table| table.id()).collect();
        for table in tables {
            let mut charts = self.compounds().iter().filter_map(|entry| entry.chart());
            if !charts.any(|chart| chart.spec.table == Some(table)) {
                self.tables.remove(table);
            }
        }
        self.drop_lost_follows();
    }

    /// Следы чужого компьютера: где лежал рисунок и таблица. Обновлять их из посылки уже не за чем.
    fn forget_origins(&mut self) {
        self.forget_drawing_files();
        let tables: Vec<_> = self.tables.iter().map(|table| table.id()).collect();
        for table in tables {
            self.tables.change(table, |spec| spec.file = None);
        }
    }

    /// Составные клипы, которые хоть где-то стоят.
    fn standing_compounds(&self) -> Vec<CompoundId> {
        let all = self.compounds().iter().map(|entry| entry.id());
        all.filter(|id| !self.clips_using_compound(*id).is_empty())
            .collect()
    }

    /// Номер, начиная с которого в проекте всё свободно.
    pub(crate) fn free_number(&self) -> u64 {
        self.ids.next()
    }

    /// Графика, которую посылка несёт.
    pub fn parcel_subject(&self) -> Option<CompoundId> {
        let mut clips = self.tracks.iter().flat_map(|track| track.clips());
        clips.find_map(Clip::compound)
    }

    /// Вливает посылку. Номера её объектов не должны совпадать с номерами проекта: совпавшее считается
    /// тем же самым — файл остаётся здешним, а содержимое графики заменяется.
    pub fn accept_parcel(
        &mut self,
        parcel: &Self,
        mark: TemplateMark,
        delivery: Delivery,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        let subject = parcel
            .parcel_subject()
            .ok_or(ClipOpError::CompoundExpected)?;
        let mut staged = self.clone();
        let standing = staged.standing_compounds();
        staged.ids = staged.ids.max(parcel.ids.clone());
        for source in parcel.media_sources() {
            if staged.media_source(source.id()).is_none() {
                let added = staged.media.add(source.clone());
                added.map_err(|_| ClipOpError::MediaSourceNotFound)?;
            }
        }
        for table in parcel.tables.iter() {
            let mut spec = table.spec().clone();
            spec.name = staged.free_table_name(&spec.name);
            staged.tables.put(table.id(), spec);
        }
        for object in parcel.objects.iter() {
            staged.objects.put(object.id(), object.spec().clone());
        }
        for (media, fix) in parcel.speech_fixes.iter() {
            staged.speech_fixes.put(media, fix.clone());
        }
        for entry in parcel.compounds() {
            staged.take_compound(parcel, entry.id())?;
        }
        staged.mark_template(subject, Some(mark));
        // Вложенная графика прежнего издания больше нигде не стоит.
        for gone in standing {
            let _still_needed = staged.remove_compound(gone);
        }
        let placed = match delivery {
            Delivery::Renew => Vec::new(),
            Delivery::Place { at, links } => {
                let landed = land_in(parcel, &staged);
                let clips = landed.tracks.iter().flat_map(|track| track.clips());
                let clips: Vec<ClipId> = clips.map(Clip::id).collect();
                let fragment = landed.copy_clip_fragment(&clips)?;
                staged.paste_clip_fragment(&fragment, at, links)?
            }
        };
        staged.follow_compounds();
        staged.tie_together();
        *self = staged;
        Ok(placed)
    }
}

#[cfg(test)]
#[path = "parcel_tests.rs"]
mod tests;
