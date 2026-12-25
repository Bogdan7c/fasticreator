//! Посылка: один составной клип вместе со всем, что ему нужно, отдельно от проекта.
//!
//! Посылка сама по себе проект, где на главном монтаже стоит один этот клип. Её пишут в файл шаблона и
//! вливают в другой проект. Номера у неё к этому времени уже другие: сдвинуть их — дело чтения файла.
use super::{
    Clip, ClipContent, ClipOpError, GapPolicy, LinkPolicy, Project, compound::TemplateMark,
};
use crate::model::{
    frame_place::Refit,
    ids::{ClipId, CompoundId, MediaId, TableId},
    media::MediaRemovalPolicy,
    project::frames::land_in,
    ruler,
    settings::FrameSize,
    time::Time,
};

/// Куда и как вливают посылку.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Поставить клип в открытый монтаж. Графика, которая в проекте уже есть, остаётся какой была.
    Place { at: Time, links: LinkPolicy },
    /// Заменить содержимое графики, которая в проекте уже есть. Клипы и всё, что у копий своё, остаются.
    Renew,
    /// Показать графику из посылки в этом клипе: у остальных копий остаётся прежняя.
    Swap { clip: ClipId },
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
            if !self.is_charted(table) {
                self.tables.remove(table);
            }
        }
        self.drop_lost_follows();
    }

    /// Следы чужого компьютера: где лежал рисунок и таблица. Обновлять их из посылки уже не за чем.
    pub(crate) fn forget_origins(&mut self) {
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

    /// Ставит графику посылки посередине кадра `frame` так, чтобы она заняла его долю `share`: на плитке
    /// маленькую плашку иначе не разглядеть.
    pub(crate) fn show_closer(&mut self, frame: FrameSize, share: f32) {
        self.settings = self
            .settings
            .with_frame_size(frame)
            .with_material_frame(frame);
        let mut clips = self.tracks.iter().flat_map(|track| track.clips());
        let Some(clip) = clips.find(|clip| clip.compound().is_some()) else {
            return;
        };
        let at = Time::from_ticks(clip.start().ticks() + clip.duration().ticks() / 2);
        let Some(area) = ruler::content_on_frame(self, clip, at) else {
            return;
        };
        let room = |side: u32, own: f32| side as f32 * share / own.max(1.0);
        let growth = room(frame.width(), area.size.x).min(room(frame.height(), area.size.y));
        let closer = Refit {
            growth,
            shift: area.center.times(-growth),
        };
        let place = closer.place(&clip.placement());
        let id = clip.id();
        let mut clips = self.tracks.iter_mut().flat_map(|track| &mut track.clips);
        if let Some(clip) = clips.find(|clip| clip.id == id) {
            clip.stand(&place);
        }
    }

    /// Графика, которую посылка несёт.
    pub fn parcel_subject(&self) -> Option<CompoundId> {
        let mut clips = self.tracks.iter().flat_map(|track| track.clips());
        clips.find_map(Clip::compound)
    }

    /// Меняет пути файлов. `None` — путь остаётся.
    pub(crate) fn relocate_media(&mut self, place_of: impl Fn(&str) -> Option<String>) {
        for source in self.media.sources_mut() {
            let place = source.asset_path().and_then(&place_of);
            if let Some(Err(error)) = place.map(|place| source.relink_asset_path(&place)) {
                eprintln!("Файл шаблона: {error:?}");
            }
        }
    }

    /// Вливает посылку и отдаёт поставленные клипы. Номера её объектов не должны совпадать с номерами
    /// проекта: совпавшее считается тем же самым.
    pub fn accept_parcel(
        &mut self,
        parcel: &Self,
        mark: TemplateMark,
        delivery: Delivery,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        let subject = parcel.parcel_subject();
        let subject = subject.ok_or(ClipOpError::CompoundExpected)?;
        // Правка многошаговая: отказ на полпути не должен оставить следа.
        let mut staged = self.clone();
        staged.ids = staged.ids.max(parcel.ids.clone());
        staged.take_belongings(parcel)?;
        let is_renewed = delivery == Delivery::Renew;
        for entry in parcel.compounds() {
            if is_renewed || staged.compound(entry.id()).is_none() {
                staged.take_compound(parcel, entry.id())?;
            }
        }
        staged.mark_template(subject, Some(mark));
        let placed = match delivery {
            Delivery::Renew => Vec::new(),
            Delivery::Swap { clip } => {
                staged.show_instead(clip, subject)?;
                vec![clip]
            }
            Delivery::Place { at, links } => {
                let landed = land_in(parcel, &staged);
                let clips = landed.tracks.iter().flat_map(|track| track.clips());
                let clips: Vec<ClipId> = clips.map(Clip::id).collect();
                let fragment = landed.copy_clip_fragment(&clips)?;
                staged.paste_clip_fragment(&fragment, at, links)?
            }
        };
        staged.drop_leftovers(self, parcel);
        staged.follow_compounds();
        staged.tie_together();
        *self = staged;
        Ok(placed)
    }

    /// Берёт из посылки файлы, таблицы и предметы.
    fn take_belongings(&mut self, parcel: &Self) -> Result<(), ClipOpError> {
        for source in parcel.media_sources() {
            if self.media_source(source.id()).is_none() {
                let added = self.media.add(source.clone());
                added.map_err(|_| ClipOpError::MediaSourceNotFound)?;
            }
        }
        for table in parcel.tables.iter() {
            let mut spec = table.spec().clone();
            spec.name = self.free_table_name(&spec.name);
            self.tables.put(table.id(), spec);
        }
        for object in parcel.objects.iter() {
            self.objects.put(object.id(), object.spec().clone());
        }
        for (media, fix) in parcel.speech_fixes.iter() {
            self.speech_fixes.put(media, fix.clone());
        }
        Ok(())
    }

    /// Клип `clip` и его звук показывают теперь графику `compound`. Всё, что у клипа своё, остаётся.
    fn show_instead(&mut self, clip: ClipId, compound: CompoundId) -> Result<(), ClipOpError> {
        let before = self.compound_of(clip)?;
        self.editable_track_of(clip)?;
        self.ensure_compound_fits(compound)?;
        let names = [before, compound].map(|id| self.compound(id).map(|it| it.name().to_owned()));
        let [was, now] = names;
        let halves = self.compound_halves(clip)?;
        for clip in self.tracks.iter_mut().flat_map(|track| &mut track.clips) {
            if !halves.contains(&clip.id) {
                continue;
            }
            clip.content = ClipContent::Compound(compound);
            // Имя, которое дал человек, остаётся.
            if Some(&clip.name) == was.as_ref()
                && let Some(now) = &now
            {
                clip.name.clone_from(now);
            }
        }
        Ok(())
    }

    /// Убирает то, что в проекте `before` не лежало или стояло, а теперь никому не нужно.
    fn drop_leftovers(&mut self, before: &Self, parcel: &Self) {
        let is_new = |compound: CompoundId| before.compound(compound).is_none();
        let standing = before.standing_compounds();
        // Графика, лежавшая в библиотеке без дела, и дальше лежит: её положил туда человек.
        let suspects: Vec<CompoundId> = self
            .compounds()
            .iter()
            .map(|entry| entry.id())
            .filter(|id| is_new(*id) || standing.contains(id))
            .collect();
        let mut removed = true;
        while removed {
            let gone = suspects
                .iter()
                .filter(|id| self.remove_compound(**id).is_ok());
            removed = gone.count() > 0;
        }
        let sources: Vec<MediaId> = parcel.media_sources().iter().map(|it| it.id()).collect();
        for media in sources {
            if before.media_source(media).is_none() {
                // Занятый файл остаётся: отказ здесь и есть ответ на вопрос, нужен ли он.
                let _still_needed =
                    self.remove_media_source(media, MediaRemovalPolicy::RefuseWhenInUse);
            }
        }
        let tables: Vec<_> = parcel.tables.iter().map(|table| table.id()).collect();
        for table in tables {
            if !self.is_charted(table) {
                self.tables.remove(table);
            }
        }
    }

    fn is_charted(&self, table: TableId) -> bool {
        let mut charts = self.compounds().iter().filter_map(|entry| entry.chart());
        charts.any(|chart| chart.spec.table == Some(table))
    }
}

#[cfg(test)]
#[path = "parcel_tests.rs"]
mod tests;
