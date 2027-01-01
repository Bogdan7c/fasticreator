//! Звук переписали под прежним именем посреди показа: дальше звучит новый, а стык не щёлкает.
use super::*;

#[test]
fn a_rewritten_sound_is_heard_from_the_next_block() {
    let level = |level: &str| {
        media(
            "level.wav",
            &format!("-f lavfi -i aevalsrc={level}|{level}:s=48000:d=8 -c:a pcm_f32le"),
        )
    };
    let folder = std::env::temp_dir().join(format!("fcut-resound-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("voice.wav");
    std::fs::copy(level("0.5"), &path).unwrap();
    let film = |content| {
        let mut film = with_clips(vec![audio_clip(1, path.clone(), 0.0, 8.0, 0.0)]);
        film.contents = FileContents::of([(path.clone(), content)]);
        film
    };
    let mut mixer = AudioMixer::new();
    let before = listen(&mut mixer, &film(1), 0.0, 1.0);
    close(before[RATE / 2], 0.5, 1e-3);
    replace_file(&path, &level("0.1"));
    let same = listen(&mut mixer, &film(1), 1.0, 0.5);
    close(same[RATE / 4], 0.5, 1e-3);
    let after = listen(&mut mixer, &film(2), 1.5, 0.5);
    close(after[RATE / 4], 0.1, 1e-3);
    let steps = after.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    let steepest = steps.fold(0.0, f32::max);
    assert!(steepest < 0.01, "щелчок: {steepest}");
    // Прочитанное лимитером вперёд звучит прежним.
    assert!(after[..READ_AHEAD / 2].iter().all(|own| *own > 0.49));
    std::fs::remove_dir_all(folder).unwrap();
}
