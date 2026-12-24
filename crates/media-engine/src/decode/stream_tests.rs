use super::*;
use crate::test_support::*;

fn recording(encoder: &str, format: &str) -> PathBuf {
    media(
        "beyond-gpu.mov",
        &format!(
            "-f lavfi -i testsrc2=s=320x180:r=30:d=4 -c:v {encoder} -preset veryfast -g 30 -bf 2 -pix_fmt {format}"
        ),
    )
}

/// Чего видеокарта не берёт, декодирует процессор: всеми ядрами и с точными кадрами. Первые два
/// файла узнаются по формату, а от третьего карта отказывается уже после открытия.
#[test]
fn what_the_gpu_cannot_decode_runs_on_all_cores() {
    for (encoder, format) in [
        ("libx264", "yuv422p10le"),
        ("libx265 -x265-params log-level=error", "yuv444p12le"),
        ("libx264", "yuv420p10le"),
    ] {
        let mut stream =
            FrameStream::open(&recording(encoder, format), Footage::Imported, |_| 0).unwrap();
        for at in [2.5, 1.0, 3.2] {
            let mut frame = stream.seek_before(seconds(at)).unwrap().unwrap();
            assert!(frame.at <= seconds(at), "{format} {at}");
            while frame.at < seconds(at) {
                let next = stream.next_frame().unwrap().unwrap();
                assert_eq!(
                    next.at.saturating_sub(frame.at),
                    MediaTime::from_ticks(crate::time::TICKS_PER_SECOND / 30),
                    "{format} {at}: пропущен кадр"
                );
                frame = next;
            }
            assert_eq!(frame.decode_path(), DecodePath::Software, "{format}");
        }
        // SAFETY: декодер открыт, поле читается между вызовами.
        let threads = unsafe { (*stream.decoder.as_ptr()).thread_count };
        assert!(threads > 1, "{format}: потоков {threads}");
    }
}
