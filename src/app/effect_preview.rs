//! Эффект под мышью: что именно показать в просмотре. Документ и история о нём не знают.
use super::EditorApp;
use crate::lut_file::read_lut;
use crate::{
    effect_library::LutKey,
    library::CreativeEntry,
    model::{
        creative::EffectKind,
        effects::EffectTarget,
        lut::{LutSettings, fitting_input},
    },
    ui::inspector::{LivePreview, PreviewPlace},
};
use color::Lut;
use std::{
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
        let place = self.preview_place();
        let effect = match entry {
            CreativeEntry::Effect { id, .. } => EffectKind::from(self.state.effects.effect(id)?),
            CreativeEntry::Lut(key) => {
                let table = self.hovered_table(key, context)?;
                let clips = match place {
                    PreviewPlace::Clip(clip) => vec![clip],
                    PreviewPlace::WholePicture => Vec::new(),
                };
                let input = fitting_input(&table, self.color_of(&clips));
                EffectKind::Lut(LutSettings::new(table, input))
            }
            _ => return None,
        };
        Some(LivePreview::NewEffect { effect, place })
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

    /// Выделенный клип, если он сейчас в кадре и его можно менять. Иначе эффект виден на всей
    /// картинке: мышь спрашивает, как он выглядит, а не куда ляжет.
    fn preview_place(&self) -> PreviewPlace {
        let document = self.controller.document();
        let at = document.shown_time(self.state.player.playhead());
        let selected = self.state.selection().clips();
        let receiver = document.effect_receiver(selected, EffectTarget::Picture);
        let mut open = document.tracks().iter().filter(|track| !track.locked());
        let is_shown = receiver.is_some_and(|id| {
            open.any(|track| {
                let mut clips = track.clips().iter();
                clips.any(|clip| clip.id() == id && (clip.start()..clip.end()).contains(&at))
            })
        });
        receiver
            .filter(|_| is_shown)
            .map_or(PreviewPlace::WholePicture, PreviewPlace::Clip)
    }
}

#[cfg(test)]
#[path = "effect_preview_tests.rs"]
mod tests;
