//! Физика сорвалась, пока ролик писали: такого файла быть не должно, даже если заранее беды никто не увидел.
use super::*;
use crate::{
    test_support::*,
    timeline::{
        LayerShutter, Material, MediaSegment, Pace, Plate, Reckoning, Stretch, VisualContent,
        VisualStyle,
    },
};
use std::sync::Arc;

/// Расчёт, который сорвался на этой секунде и дальше ничего не знает.
#[derive(Debug)]
struct BrokenFrom(f64);

impl Reckoning for BrokenFrom {
    fn is_done_until(&self, _: MediaTime) -> bool {
        true
    }

    fn broken_within(&self, within: MediaRange) -> Option<u64> {
        (within.end > seconds(self.0)).then_some(7)
    }
}

/// Графика, внутри которой падает предмет. Первую секунду она идёт вдвое медленнее обычного, потом вчетверо быстрее, и у предмета включён
/// смаз. Последний кадр двух секунд показывает 4,367 с содержимого, а затвор на нём открыт до 4,4 с.
fn speeding_up(breaks_at: f64) -> Timeline {
    let segment = |material| MediaSegment::new(material, MediaTime::ZERO);
    let plate = Plate {
        segment: segment(Material::Silence),
        sides: [40.0, 40.0],
    };
    let mut body = clip(1, VisualContent::Plate(plate), VisualStyle::default());
    body.range = range(0.0, 10.0);
    body.reckoning = Some(Arc::new(BrokenFrom(breaks_at)));
    body.shutter = Some(LayerShutter {
        share: 0.5,
        most_samples: 8,
    });
    let mut inner = timeline(vec![vec![body]]);
    inner.duration = seconds(10.0);
    let mut content = segment(Material::Montage(Arc::new(inner)));
    let stretch = |offset, source, speed| Stretch {
        offset: seconds(offset),
        source: seconds(source),
        speed,
    };
    content.pace = Pace::Varying([stretch(0.0, 0.0, 0.5), stretch(1.0, 0.5, 4.0)].into());
    let mut graphic = clip(2, VisualContent::Media(content), VisualStyle::default());
    graphic.range = range(0.0, 2.0);
    timeline(vec![vec![graphic]])
}

/// Предсказания здесь нет вовсе: записывают файл, и всё решает само рисование.
#[test]
fn a_frame_without_its_physics_never_gets_into_a_file() {
    let folder = std::env::temp_dir().join(format!("fasticreator-torn-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let written = |breaks_at: f64| {
        let settings = ExportSettings {
            path: folder.join("film.mp4"),
            publishing: Publishing::default(),
            range: range(0.0, 2.0),
            size: PixelSize {
                width: 64,
                height: 36,
            },
            frame_rate: FrameRate {
                numerator: 30,
                denominator: 1,
            },
            container: Container::Mp4,
            codec: VideoCodec::H264,
            video_bit_rate: 1_000_000,
            sound: SoundTrack::None,
        };
        let outcome = stand::export_with_ready_picture(
            ExportErrand::default(),
            &gpu(),
            &speeding_up(breaks_at),
            &settings,
            &AtomicBool::new(false),
            &mut |_| {},
        );
        let has_file = settings.path.exists();
        std::fs::remove_file(&settings.path).ok();
        (outcome, has_file)
    };
    // Сбой пришёлся на вторую половину выдержки последнего кадра.
    let (outcome, has_file) = written(4.38);
    let is_told = matches!(outcome, Err(EngineError::PhysicsBroke));
    assert!(is_told && !has_file, "{outcome:?}, файл: {has_file}");
    // А этот — уже после неё.
    let (outcome, has_file) = written(4.41);
    outcome.unwrap();
    assert!(has_file);
    std::fs::remove_dir_all(&folder).ok();
}
