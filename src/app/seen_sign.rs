//! Дошёл ли до экрана кадр, которого ждут: с подписью, что микрофон включает программа, или со словами о том, что сказанное пропало.
//!
//! Слова «показан» в Vulkan нет, а угадывать, свёрнуто ли окно, ненадёжно: Wayland об этом молчит. Доказывает показ следующий кадр. Wayland выдаёт его окну только в ответ на прошлый, когда тот
//! дошёл до экрана (`wl_surface.frame`, его просит `pre_present_notify`), а свёрнутому окну не выдаёт вовсе. Вдобавок спрашивают и очередь показа: пока кадр стоит в ней, увидеть его никто не мог. Выброшенный
//! кадр и тот, о котором ничего не известно, — не доказательство: ждут следующего, пока не выйдет срок.
use gpu::FrameFate;

/// Которая по счёту подпись. Кадр с прошлой о новой ничего не говорит.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SignNumber(u64);

impl SignNumber {
    pub(crate) const fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// Следит за первым кадром с подписью. `T` — номер кадра в очереди показа.
struct SightWatch<T> {
    sent: Option<(T, SignNumber)>,
}

impl<T> Default for SightWatch<T> {
    fn default() -> Self {
        Self { sent: None }
    }
}

impl<T: Copy> SightWatch<T> {
    /// Очередь показа приняла кадр. `sign` — подпись, которая в нём есть и которой ещё никто не видел.
    fn accepted(&mut self, frame: T, sign: Option<SignNumber>) {
        let watched = self.sent.map(|(_, sign)| sign);
        // Ждут первого кадра с этой подписью. Перейди ожидание на следующий, оно не кончилось бы: последний кадр всегда ещё в очереди.
        if watched != sign {
            self.sent = sign.map(|sign| (frame, sign));
        }
    }

    /// Окну дали следующий кадр. `fate` — что стало с тем, за которым следят. Отдаёт подпись, которую показали.
    fn next_frame(&mut self, fate: impl FnOnce(T) -> FrameFate) -> Option<SignNumber> {
        let (frame, sign) = self.sent?;
        match fate(frame) {
            FrameFate::Queued => None,
            // Окно поменяли раньше, чем кадр показали, или спросить о нём больше не у кого. Подпись всё ещё рисуют: ждут следующего кадра с ней.
            FrameFate::Dropped | FrameFate::Unknown => {
                self.sent = None;
                None
            }
            FrameFate::Completed => {
                self.sent = None;
                Some(sign)
            }
        }
    }
}

/// Что в собранном кадре есть и чего ещё никто не видел.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Signs {
    /// Кто включает микрофон.
    pub program: Option<SignNumber>,
    /// Беда записи голоса.
    pub trouble: Option<SignNumber>,
}

/// Рассказывает ли драйвер, что стало с кадром.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameReports {
    Given,
    Missing,
}

/// Всё, за чем следят: очередь показа у этого одна.
pub(crate) struct Sights<T> {
    program: SightWatch<T>,
    trouble: SightWatch<T>,
}

impl<T> Default for Sights<T> {
    fn default() -> Self {
        Self {
            program: SightWatch::default(),
            trouble: SightWatch::default(),
        }
    }
}

impl<T: Copy> Sights<T> {
    /// Очередь показа приняла кадр, в котором есть `unseen`.
    pub(crate) fn accepted(&mut self, frame: T, unseen: Signs) {
        self.program.accepted(frame, unseen.program);
        self.trouble.accepted(frame, unseen.trouble);
    }

    /// Окну дали следующий кадр. Отдаёт то, что показали.
    ///
    /// Драйвер о кадрах молчит — микрофон программе не включат вовсе, а словам о беде довольно и следующего кадра: иначе на такой машине окно не закрылось бы само никогда.
    pub(crate) fn next_frame(
        &mut self,
        fate: impl Fn(T) -> FrameFate,
        reports: FrameReports,
    ) -> Signs {
        Signs {
            program: self.program.next_frame(&fate),
            trouble: self.trouble.next_frame(|frame| match reports {
                FrameReports::Given => fate(frame),
                FrameReports::Missing => FrameFate::Completed,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: SignNumber = SignNumber(1);
    const SECOND: SignNumber = SignNumber(2);

    /// Кадр с подписью приняли, а следующего окну не дали: о показе никто и не спросит. Дали — подпись видели.
    #[test]
    fn a_sign_is_seen_only_with_the_frame_after_it() {
        let mut watch = SightWatch::default();
        watch.accepted(1, None);
        assert_eq!(watch.next_frame(|_| unreachable!()), None);
        watch.accepted(2, Some(FIRST));
        assert_eq!(watch.next_frame(|_| FrameFate::Completed), Some(FIRST));
        assert_eq!(
            watch.next_frame(|_| unreachable!()),
            None,
            "второй раз не видят"
        );
    }

    /// Драйвер о кадрах не рассказывает. Слова о беде увидены со следующим кадром, а подпись программы — никогда: по ней включают микрофон.
    #[test]
    fn a_silent_driver_shows_words_but_never_the_program() {
        let unseen = Signs {
            program: Some(FIRST),
            trouble: Some(SECOND),
        };
        let shown = |reports, fate| {
            let mut sights = Sights::default();
            assert_eq!(sights.next_frame(|_| fate, reports), Signs::default());
            sights.accepted(1, unseen);
            sights.next_frame(|_| fate, reports)
        };
        let only_words = Signs {
            program: None,
            ..unseen
        };
        assert_eq!(shown(FrameReports::Missing, FrameFate::Unknown), only_words);
        assert_eq!(
            shown(FrameReports::Given, FrameFate::Unknown),
            Signs::default()
        );
        assert_eq!(
            shown(FrameReports::Given, FrameFate::Queued),
            Signs::default()
        );
        assert_eq!(shown(FrameReports::Given, FrameFate::Completed), unseen);
    }

    /// Пока первый кадр стоит в очереди, окно рисует новые. Спрашивают всё равно о первом.
    #[test]
    fn a_frame_in_the_queue_is_not_seen_yet() {
        let mut watch = SightWatch::default();
        for frame in 1..4 {
            watch.accepted(frame, Some(FIRST));
            let asked = |frame| {
                assert_eq!(frame, 1);
                FrameFate::Queued
            };
            assert_eq!(watch.next_frame(asked), None);
        }
        assert_eq!(watch.next_frame(|_| FrameFate::Completed), Some(FIRST));
    }

    /// Кадр до экрана не дошёл, или подпись сменилась: прежний кадр за новую не отвечает.
    #[test]
    fn a_lost_frame_and_an_old_sign_prove_nothing() {
        let mut watch = SightWatch::default();
        for fate in [FrameFate::Dropped, FrameFate::Unknown] {
            watch.accepted(1, Some(FIRST));
            assert_eq!(watch.next_frame(|_| fate), None, "{fate:?}");
            assert_eq!(watch.next_frame(|_| unreachable!()), None);
        }
        watch.accepted(2, Some(FIRST));
        watch.accepted(3, Some(SECOND));
        let asked = |frame| {
            assert_eq!(frame, 3);
            FrameFate::Completed
        };
        assert_eq!(watch.next_frame(asked), Some(SECOND));
        watch.accepted(4, Some(FIRST));
        watch.accepted(5, None);
        assert_eq!(
            watch.next_frame(|_| unreachable!()),
            None,
            "ждать уже нечего"
        );
    }
}
