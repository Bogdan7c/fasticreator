#![allow(clippy::unwrap_used)]
//! Ход пробы: пауза, «Стоп», признаки жизни и кого винить. Кодер здесь подставной, а готовый ролик читают по-настоящему.
use super::*;
use crate::{
    films::FilmMatrix,
    test_support::{gpu, media},
};
use std::sync::atomic::{AtomicUsize, Ordering};

const SIDE: PixelSize = PixelSize {
    width: 128,
    height: 72,
};
/// Столько стоит проба в этих проверках. Поделённая на кадры, пауза всё ещё куда больше труда над крошечной картинкой.
const PAUSE: Duration = Duration::from_secs(1);
/// Сколько кадров кодер копит и отдаёт только в конце.
const KEPT_BACK: usize = 5;

/// «Кодирует» мгновенно: настоящий ролик написан заранее.
struct ReadyFilm {
    path: PathBuf,
    codec: Codec,
}

#[derive(Clone, Copy)]
enum Codec {
    /// Его читает и видеокарта.
    Ffv1,
    /// Его не читает ни одна.
    Huffyuv,
}

impl Film for ReadyFilm {
    fn add(&mut self, _: &Texture) -> Result<()> {
        Ok(())
    }

    fn matrix(&self) -> FilmMatrix {
        FilmMatrix::Bt709
    }

    fn finish_in_steps(self: Box<Self>, step: crate::export::Step<'_>) -> Result<()> {
        (0..KEPT_BACK).try_for_each(|_| step())?;
        let codec = match self.codec {
            Codec::Ffv1 => "ffv1",
            Codec::Huffyuv => "huffyuv",
        };
        let size = format!("{}x{}", SIDE.width, SIDE.height);
        let ready = media(
            &format!("trial-{codec}.mkv"),
            &format!(
                "-f lavfi -i testsrc2=s={size}:r=30 -frames:v {FRAMES} -pix_fmt yuv422p -c:v {codec}"
            ),
        );
        std::fs::copy(ready, self.path).unwrap();
        Ok(())
    }
}

/// Пробует с таким кодером. После себя проба не оставляет ничего, чем бы ни кончилась.
fn tried_by(
    open: OpenFilm<'_>,
    reader: Reader,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Judged> {
    static NUMBER: AtomicUsize = AtomicUsize::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let name = format!("fasticreator-course-{}-{number}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let scene = Scene {
        folder: &folder,
        size: SIDE,
        reader,
    };
    let judged = trial(&gpu(), &scene, open, Course::new(COURSE, cancel, progress));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    std::fs::remove_dir(folder).unwrap();
    judged
}

fn tried(cancel: &AtomicBool, progress: &mut dyn FnMut(f32)) -> Result<Judged> {
    tried_by(&written_in(Codec::Ffv1), Reader::Any, cancel, progress)
}

fn written_in(codec: Codec) -> impl Fn(&Path, PixelSize, f64) -> Result<Box<dyn Film>> {
    move |path, _, _| {
        let path = path.to_owned();
        Ok(Box::new(ReadyFilm { path, codec }))
    }
}

/// Пока показывают монтаж, проба стоит, и её числа от этого не хуже.
#[test]
fn a_pause_is_not_counted() {
    let mut calls = 0;
    // Посреди записи и посреди второго круга чтения: как раз эти части и мерят.
    let pauses = [STEPS + FRAMES / 2, COURSE + KEPT_BACK - FRAMES / 2];
    let judged = tried(&AtomicBool::new(false), &mut |_| {
        calls += 1;
        if pauses.contains(&calls) {
            std::thread::sleep(PAUSE);
        }
    });
    let Ok(Judged::Works(trial)) = judged else {
        panic!("{judged:?}");
    };
    let paused = PAUSE / FRAMES as u32;
    assert!(trial.write < paused, "{trial:?}");
    assert!(trial.read < paused, "{trial:?}");
    assert!(!trial.read.is_zero());
}

/// Остановить пробу можно, пока она рисует картинки, пишет, дописывает и читает. Дальше этого шага она не идёт.
#[test]
fn a_stop_is_heard_at_every_step() {
    for last in [
        1,
        STEPS + 1,
        STEPS + FRAMES + KEPT_BACK,
        COURSE + KEPT_BACK - 1,
    ] {
        let cancel = AtomicBool::new(false);
        let mut calls = 0;
        let judged = tried(&cancel, &mut |_| {
            calls += 1;
            cancel.store(calls == last, Ordering::Relaxed);
        });
        assert!(matches!(judged, Err(EngineError::Cancelled)), "{judged:?}");
        assert_eq!(calls, last);
    }
}

/// О себе проба говорит на каждом шаге, и пока кодер дописывает тоже: по молчанию её приняли бы за зависшую.
#[test]
fn the_trial_tells_of_itself_all_the_way() {
    let mut shares = Vec::new();
    let judged = tried(&AtomicBool::new(false), &mut |share| shares.push(share));
    assert!(matches!(judged, Ok(Judged::Works(_))), "{judged:?}");
    assert_eq!(shares.len(), COURSE + KEPT_BACK);
    assert!(shares.is_sorted());
    assert_eq!(shares.last(), Some(&1.0));
}

/// Приговор выносят, только когда отказал кодер. Полный диск, нехватка памяти и потерянная видеокарта — беды компьютера: завтра та же запись получится.
#[test]
fn only_a_refusal_of_the_coder_blames_the_film() {
    let no_memory = ffmpeg_next::Error::Other {
        errno: ffmpeg_next::ffi::ENOMEM,
    };
    let disk = || EngineError::Output {
        path: "trial".into(),
        reason: "No space left on device".to_owned(),
    };
    let is_blamed = |error: EngineError| {
        let open = |_: &Path, _, _| -> Result<Box<dyn Film>> { Err(error.clone()) };
        let judged = tried_by(&open, Reader::Any, &AtomicBool::new(false), &mut |_| ());
        match judged {
            Ok(Judged::Unfit(why)) => {
                assert_eq!(why, error);
                true
            }
            Err(why) => {
                assert_eq!(why, error);
                false
            }
            Ok(Judged::Works(_)) => panic!("ролика не было"),
        }
    };
    assert!(is_blamed(EngineError::Encode(
        "нет кодера av1_vaapi".into()
    )));
    assert!(is_blamed(EngineError::InvalidRequest("unknown key".into())));
    assert!(is_blamed(EngineError::gpu(GpuFault::Other, "import")));
    assert!(!is_blamed(EngineError::Encode(format!(
        "libx264: {no_memory}"
    ))));
    assert!(!is_blamed(disk()));
    for fault in [
        GpuFault::Unavailable,
        GpuFault::Lost,
        GpuFault::OutOfMemory,
        GpuFault::Timeout,
    ] {
        assert!(!is_blamed(EngineError::gpu(fault, "беда")), "{fault:?}");
    }
}

/// Плёнку кеша читает видеокарта. Ролик, который даётся только процессору, ей не годится.
#[test]
fn a_film_the_card_cannot_read_is_unfit_for_the_cache() {
    let never = AtomicBool::new(false);
    let open = written_in(Codec::Huffyuv);
    let judged = tried_by(&open, Reader::OnlyCard, &never, &mut |_| ());
    assert!(matches!(judged, Ok(Judged::Unfit(_))), "{judged:?}");
}
