//! Кадр в файл, секунда звука и вывод видео с ходом.
//!
//! ```text
//! fasticreator --connectors add "My renderer" --level edit --folder ~/Videos --export
//! FASTICREATOR_SECRET=fcreator_… cargo run -p client --example media -- my-renderer-1a2b3c ~/Videos [сокет]
//! ```
//!
//! В папке появятся `frame.ppm`, `sound.wav` и `film.mp4`. Готового видео редактор без просьбы не заменит: запустите второй раз —
//! и он откажет.
use client::{
    Client, Entrance, Local, Picture, Settings, Sound,
    protocol::{JobState, Place, VariantId},
};
use serde_json::json;
use std::{
    error::Error,
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let connector = args.next().ok_or("name the connector")?;
    // Путь нужен целиком: редактор живёт в другой папке.
    let folder = PathBuf::from(args.next().ok_or("name the folder for the files")?);
    let folder = folder.canonicalize()?;
    let secret = std::env::var("FASTICREATOR_SECRET")?;
    let editor = args
        .next()
        .map_or_else(Local::newest, |path| Ok(Local::at(path)))?;
    let entrance = Entrance::knock(&connector, &secret)?;
    let client = Client::connect(editor, entrance, Settings::named("Media example")?)?;
    let place = Place::root(VariantId(1));

    // Кадр подтверждённой версии. Размер называют рамкой: пропорции монтажа остаются его собственными.
    let picture = client.picture(
        json!({ "at": "0s", "within": { "width": 640, "height": 640 } }),
        place.clone(),
    )?;
    write_picture(&folder.join("frame.ppm"), &picture)?;
    println!("frame: {}x{}", picture.width, picture.height);
    if picture.lease.is_draft {
        println!(
            "the frame is a draft, it lacks: {:?}",
            picture.lease.lacking
        );
    }

    // Номера отсчётов целые: соседние участки стыкуются без щелчка.
    let sound = client.sound(json!({ "first_frame": 0, "frames": 48_000 }), place)?;
    write_sound(&folder.join("sound.wav"), &sound)?;
    println!(
        "sound: {} samples, {} Hz, {} channels",
        sound.samples.len(),
        sound.rate,
        sound.channels
    );

    let job = client.export(json!({ "path": folder.join("film.mp4") }))?;
    let done = client.wait_for_job(job, |job| match job.state {
        JobState::Queued { .. } => println!("export: waiting"),
        JobState::Running { progress } => {
            println!("export: {:.0} %", progress.unwrap_or_default() * 100.0);
        }
        _ => {}
    })?;
    match done.state {
        JobState::Done { .. } => println!("export: done"),
        // Причина названа постоянным именем; пути и слова системы видит только владелец редактора.
        other => return Err(format!("the export did not finish: {other:?}").into()),
    }
    client.close();
    Ok(())
}

/// PPM понимает почти всякая программа для картинок, а писать его можно без библиотек. Непрозрачности в нём нет.
fn write_picture(path: &Path, picture: &Picture) -> std::io::Result<()> {
    let mut file = BufWriter::new(File::create(path)?);
    write!(file, "P6\n{} {}\n255\n", picture.width, picture.height)?;
    for [red, green, blue, _] in picture.pixels.as_chunks().0 {
        file.write_all(&[*red, *green, *blue])?;
    }
    file.flush()
}

/// WAV с отсчётами как есть: дробными, по четыре байта.
fn write_sound(path: &Path, sound: &Sound) -> Result<(), Box<dyn Error>> {
    /// Так WAV называет дробные отсчёты.
    const FLOAT: u16 = 3;
    const SAMPLE: u16 = size_of::<f32>() as u16;
    let bytes = u32::try_from(sound.samples.len())? * u32::from(SAMPLE);
    let block = sound.channels * SAMPLE;
    let mut file = BufWriter::new(File::create(path)?);
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + bytes).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16_u32.to_le_bytes())?;
    file.write_all(&FLOAT.to_le_bytes())?;
    file.write_all(&sound.channels.to_le_bytes())?;
    file.write_all(&sound.rate.to_le_bytes())?;
    file.write_all(&(sound.rate * u32::from(block)).to_le_bytes())?;
    file.write_all(&block.to_le_bytes())?;
    file.write_all(&(SAMPLE * 8).to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&bytes.to_le_bytes())?;
    for sample in &sound.samples {
        file.write_all(&sample.to_le_bytes())?;
    }
    Ok(file.flush()?)
}
