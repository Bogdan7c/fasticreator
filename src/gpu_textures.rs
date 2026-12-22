//! Готовые текстуры движка внутри интерфейса, без копирования.
//!
//! Рисовальщик общий: окно рисует им панели, а приложение регистрирует в нём кадры видео.
//! Текстура живёт, пока жив [`NativeTexture`], и освобождается после показа кадра окна,
//! в котором могла использоваться.
use crate::painter::Painter;
use media_engine::{Gpu, playback::Wake};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Всё, что движку нужно от окна.
#[derive(Clone)]
pub(crate) struct GpuSession {
    pub(crate) gpu: Gpu,
    pub(crate) textures: Arc<GpuTextures>,
    /// Просит окно нарисовать новый кадр; можно вызывать из любого потока.
    pub(crate) wake: Wake,
}

pub(crate) struct GpuTextures {
    painter: Mutex<Painter>,
    /// Больше не нужные номера: кадр окна, который их рисует, ещё мог не уйти на экран.
    retired: Mutex<Vec<egui::TextureId>>,
}

impl GpuTextures {
    pub(crate) fn new(painter: Painter) -> Self {
        Self {
            painter: Mutex::new(painter),
            retired: Mutex::default(),
        }
    }

    /// Паника соседа не должна оставить окно без рендера: его состояние остаётся целым.
    pub(crate) fn painter(&self) -> MutexGuard<'_, Painter> {
        self.painter.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn register(self: &Arc<Self>, texture: &gpu::Texture) -> NativeTexture {
        NativeTexture {
            id: self.painter().register(texture.clone()),
            size: egui::vec2(texture.width() as f32, texture.height() as f32),
            textures: self.clone(),
        }
    }

    /// Освобождает ненужные текстуры. Вызывать после отправки кадра окна.
    pub(crate) fn release_retired(&self) {
        let retired =
            std::mem::take(&mut *self.retired.lock().unwrap_or_else(PoisonError::into_inner));
        if retired.is_empty() {
            return;
        }
        let mut painter = self.painter();
        for id in retired {
            painter.free(id);
        }
    }
}

/// Текстура движка, известная интерфейсу под номером.
pub(crate) struct NativeTexture {
    id: egui::TextureId,
    size: egui::Vec2,
    textures: Arc<GpuTextures>,
}

impl NativeTexture {
    pub(crate) fn sized(&self) -> egui::load::SizedTexture {
        egui::load::SizedTexture::new(self.id, self.size)
    }
}

impl Drop for NativeTexture {
    fn drop(&mut self) {
        self.textures
            .retired
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(self.id);
    }
}
