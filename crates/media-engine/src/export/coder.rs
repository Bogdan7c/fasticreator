//! Кодер картинки без файла: кадры на входе, пакеты на выходе. Куда им лечь, решает тот, кто его ведёт.
use super::muxer::Muxer;
use crate::{
    error::{EngineError, Result},
    render::FrameRenderer,
};
use ffmpeg_next::{Packet, Rational, frame, picture};
use gpu::Texture;

/// Вправе ли кадр опираться на соседей.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameKind {
    Any,
    /// Читать файл начнут с него, и соседей у него нет.
    Key,
}

/// Подписывает кадр: какой он по счёту и чего от него ждут.
pub(crate) fn mark(frame: &mut frame::Video, index: i64, kind: FrameKind) {
    frame.set_pts(Some(index));
    frame.set_kind(match kind {
        FrameKind::Any => picture::Type::None,
        FrameKind::Key => picture::Type::I,
    });
}

/// Повторить просят то, чего ещё не было.
pub(crate) fn nothing_to_repeat() -> EngineError {
    EngineError::Encode("кадров ещё не было".into())
}

/// Один кодер и сколько угодно файлов под ним.
pub(crate) trait PictureCoder {
    /// Заводит в файле дорожку: следующие пакеты пойдут в неё.
    fn join(&mut self, muxer: &mut Muxer) -> Result<()>;

    /// Кладёт картинку кадром с этим номером.
    fn add(
        &mut self,
        renderer: &mut FrameRenderer,
        picture: &Texture,
        index: i64,
        kind: FrameKind,
    ) -> Result<()>;

    /// Отдаёт кодеру последний кадр ещё раз, под новым номером.
    fn repeat(&mut self, index: i64) -> Result<()>;

    /// Кадров больше не будет.
    fn end(&mut self) -> Result<()>;

    /// Отдаёт `write` всё, что уже готово.
    fn take(&mut self, write: &mut dyn FnMut(Packet) -> Result<()>) -> Result<()>;

    /// Номер дорожки в нынешнем файле и единица её времени.
    fn track(&self) -> (usize, Rational);
}
