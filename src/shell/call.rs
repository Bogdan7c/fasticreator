//! Просьбы к циклу окна из чужих потоков.
use egui::Context;
use media_engine::playback::Wake;
use std::{sync::Arc, time::Instant};

/// Просьба к циклу окна из другого потока.
#[derive(Clone, Copy, Debug)]
pub(super) enum Call {
    /// Перерисовать окно к этому моменту: приходит от egui.
    RepaintAt(Instant),
    /// Что-то случилось. Просыпается цикл, а разбирает это редактор: кадром или, если его закрывают, без кадра.
    News,
    /// Система просит закончить. Кадра для этого не ждут: свёрнутому окну его могут и не дать.
    EndOfWork,
}

/// Чем окно будят чужие потоки.
///
/// Одной просьбы о кадре мало: пока его не нарисовали, egui считает все следующие той же самой и дальше не передаёт. Свёрнутому окну кадров не дают вовсе, и вторая новость
/// до него уже не дошла бы, а закрывается оно и тогда.
pub(super) fn waker(context: &Context, call: impl Fn(Call) + Send + Sync + 'static) -> Wake {
    let context = context.clone();
    Arc::new(move || {
        context.request_repaint();
        call(Call::News);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// Свёрнутому окну кадров не дают, а закрывается оно и тогда: цикл обязан услышать каждую новость, а не одну на кадр.
    #[test]
    fn every_piece_of_news_reaches_the_loop_though_no_frame_is_drawn() {
        let context = Context::default();
        let (tell, told) = channel();
        let own = tell.clone();
        context.set_request_repaint_callback(move |_| {
            own.send(Call::RepaintAt(Instant::now())).unwrap();
        });
        let wake = waker(&context, move |call| tell.send(call).unwrap());
        for news in 1..=3 {
            wake();
            assert!(told.try_iter().count() > 0, "новость {news} пропала");
        }
    }
}
