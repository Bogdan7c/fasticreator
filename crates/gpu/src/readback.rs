//! Чтение видеопамяти процессором. Только для проверок.
use crate::{
    buffer::Buffer,
    error::Result,
    queue::Gpu,
    texture::{Size, Texture},
};
use std::time::Duration;

/// Дольше исправная видеокарта одну картинку не отдаёт даже на процессоре.
const PATIENCE: Duration = Duration::from_secs(20);

/// Пиксели текстуры построчно, без пропусков между строками.
pub struct PixelRows {
    pub size: Size,
    pub bytes: Vec<u8>,
}

impl Gpu {
    pub fn read_texture(&self, texture: &Texture) -> Result<PixelRows> {
        let size = texture.size();
        let length =
            size.width as usize * size.height as usize * texture.format().bytes_per_pixel();
        let buffer = Buffer::for_reading(self.device(), length)?;
        let mut recorder = self.recorder()?;
        recorder.copy_to_buffer(texture, &buffer);
        let submission = recorder.submit()?;
        self.wait(submission, PATIENCE)?;
        Ok(PixelRows {
            size,
            bytes: buffer.bytes()?[..length].to_vec(),
        })
    }
}
