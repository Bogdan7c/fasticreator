//! Готовые текстуры движка внутри интерфейса, без копирования.
//!
//! Рендер egui общий: окно рисует им панели, а приложение регистрирует в нём кадры видео.
//! Текстура живёт, пока жив [`NativeTexture`], и освобождается после показа кадра окна,
//! в котором могла использоваться.
use media_engine::{gpu::GpuContext, playback::Wake};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Всё, что движку нужно от окна.
#[derive(Clone)]
pub(crate) struct GpuSession {
    pub(crate) context: GpuContext,
    pub(crate) textures: Arc<GpuTextures>,
    /// Просит окно нарисовать новый кадр; можно вызывать из любого потока.
    pub(crate) wake: Wake,
}

pub(crate) struct GpuTextures {
    device: wgpu::Device,
    renderer: Mutex<egui_wgpu::Renderer>,
    /// Больше не нужные номера: кадр окна, который их рисует, ещё мог не уйти на экран.
    retired: Mutex<Vec<egui::TextureId>>,
}

impl GpuTextures {
    pub(crate) fn new(device: wgpu::Device, renderer: egui_wgpu::Renderer) -> Self {
        Self {
            device,
            renderer: Mutex::new(renderer),
            retired: Mutex::default(),
        }
    }

    /// Паника соседа не должна оставить окно без рендера: его состояние остаётся целым.
    pub(crate) fn renderer(&self) -> MutexGuard<'_, egui_wgpu::Renderer> {
        self.renderer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn register(self: &Arc<Self>, texture: &wgpu::Texture) -> NativeTexture {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let id =
            self.renderer()
                .register_native_texture(&self.device, &view, wgpu::FilterMode::Linear);
        NativeTexture {
            id,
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
        let mut renderer = self.renderer();
        for id in &retired {
            renderer.free_texture(id);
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
