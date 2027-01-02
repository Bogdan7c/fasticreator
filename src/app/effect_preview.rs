//! Эффект под мышью: что именно показать в просмотре. Документ и история о нём не знают.
use super::{EditorApp, effect_placing::Placing};
use crate::lut_file::read_lut;
use crate::{
    effect_library::LutKey,
    library::CreativeEntry,
    model::{creative::EffectKind, effects::EffectTarget, source_color::SourceColor},
    ui::inspector::LivePreview,
};
use color::Lut;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
};

/// Таблица, на плитке которой стоит мышь.
pub(super) struct LutReading {
    key: LutKey,
    answer: Receiver<Option<Arc<Lut>>>,
    table: Option<Arc<Lut>>,
}

impl LutReading {
    fn start(key: LutKey, path: PathBuf, context: egui::Context) -> std::io::Result<Self> {
        let (result, answer) = channel();
        std::thread::Builder::new()
            .name("lut-preview".into())
            .spawn(move || {
                // Что не так с негодным файлом, говорит его плитка.
                // Мышь могла уйти к другой таблице: тогда ответ никому не нужен.
                if result.send(read_lut(&path).ok()).is_ok() {
                    context.request_repaint();
                }
            })?;
        Ok(Self {
            key,
            answer,
            table: None,
        })
    }

    fn table(&mut self) -> Option<Arc<Lut>> {
        if let Ok(answer) = self.answer.try_recv() {
            self.table = answer;
        }
        self.table.clone()
    }
}

impl EditorApp {
    /// Показ для плитки, на которой стоит мышь. Просьба действует один кадр окна.
    pub(super) fn take_effect_preview(&mut self, context: &egui::Context) -> Option<LivePreview> {
        let Some(entry) = self.hovered_tile.take() else {
            // Таблица больше не нужна ни окну, ни видеопамяти.
            self.lut_reading = None;
            return None;
        };
        let placing = match entry {
            CreativeEntry::Effect { id, .. } => {
                Placing::Effect(EffectKind::from(self.state.effects.effect(id)?))
            }
            CreativeEntry::Lut(key) => Placing::Table(self.hovered_table(key, context)?),
            _ => return None,
        };
        Some(self.preview_of(&placing))
    }

    /// Показ на тех, кому эффект достанется по щелчку. Пока ни одного из них нет в кадре, эффект виден на всей картинке: мышь
    /// спрашивает, как он выглядит, а не куда ляжет.
    ///
    /// Получатели берутся все, а не только видимые сейчас: невидимые кадру ничего не стоят, а набор, не зависящий от
    /// курсора, не заставляет пересобирать монтаж на ходу воспроизведения.
    fn preview_of(&self, placing: &Placing) -> LivePreview {
        let selected = self.state.selection().clips();
        let receivers = self.planned_receivers(selected, EffectTarget::Picture);
        let command = self
            .is_any_in_frame(&receivers.clips)
            .then(|| self.addition(&receivers.clips, placing))
            .flatten();
        command.map_or_else(
            || LivePreview::NewLayer(placing.kind_on(SourceColor::AsRecorded)),
            |command| LivePreview::Edit(Box::new(command)),
        )
    }

    /// Есть ли среди `clips` хоть один под курсором плеера и на незапертой дорожке.
    fn is_any_in_frame(&self, clips: &[crate::model::ids::ClipId]) -> bool {
        let document = self.controller.document();
        let at = document.shown_time(self.state.player.playhead());
        let clips: HashSet<_> = clips.iter().collect();
        let open = document.tracks().iter().filter(|track| !track.locked());
        open.flat_map(|track| track.clips())
            .any(|clip| clips.contains(&clip.id()) && (clip.start()..clip.end()).contains(&at))
    }

    /// Таблица под мышью. Большой файл читается заметное время, поэтому делает это отдельный
    /// поток: окно не дёргается, а таблица видна, как только готова.
    fn hovered_table(&mut self, key: LutKey, context: &egui::Context) -> Option<Arc<Lut>> {
        if self
            .lut_reading
            .as_ref()
            .is_none_or(|known| known.key != key)
        {
            let path = self.state.effects.luts().get(key)?.path().to_owned();
            self.lut_reading = LutReading::start(key, path, context.clone())
                .inspect_err(|error| eprintln!("LUT preview: {error}"))
                .ok();
        }
        self.lut_reading.as_mut()?.table()
    }
}

#[cfg(test)]
#[path = "effect_preview_tests.rs"]
mod tests;
