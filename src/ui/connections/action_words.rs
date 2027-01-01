//! Действия программ словами для человека: что сделано («Saved the project») и о чём просят («save the project»).
use protocol::ShelfName;
use std::borrow::Cow;

/// Что действие сделало. `None` — слов ещё не придумали: имени из языка сообщений человеку не показывают, и о таком действии
/// напоминает проверка `every_action_has_words_for_the_person`.
pub fn acted(action: &str, shelf: Option<ShelfName>) -> Option<String> {
    words_of(action, shelf).map(|(done, _)| done.into_owned())
}

/// Чего действие хочет, словами после «To»: так окно называет дело, о котором спрашивает.
pub fn wanted(action: &str) -> Option<String> {
    words_of(action, None).map(|(_, asked)| asked.into_owned())
}

fn words_of(
    action: &str,
    shelf: Option<ShelfName>,
) -> Option<(Cow<'static, str>, Cow<'static, str>)> {
    let thing = shelf.map_or("something of yours", thing);
    let on_shelf =
        |done: String, asked: &str| Some((done.into(), format!("{asked} {thing}").into()));
    let (done, asked) = match action {
        "project.save" | "project.save_as" => ("Saved the project", "save the project"),
        "project.open" => ("Opened a project", "open a project"),
        "project.new" => ("Started a new project", "start a new project"),
        "export.video" => ("Started a video export", "export a video"),
        "export.retry" => ("Repeated a video export", "repeat a video export"),
        "diagnostics.capture" => (
            "Looked inside the frame on screen",
            "look inside the frame on screen",
        ),
        "diagnostics.save_report" => ("Saved a diagnostics report", "save a diagnostics report"),
        "job.cancel" => ("Stopped its own work", "stop its own work"),
        "sound.balance" => ("Balanced the sound", "balance the sound"),
        "media.source.relink" => ("Located a missing file", "locate a missing file"),
        "media.source.renew" => ("Read a changed file again", "read a changed file again"),
        "media.source.check" => ("Check the project’s files", "check the project’s files"),
        "models.fetch" => ("Downloaded a model", "download a model"),
        "effect.check" => ("Checked an effect", "check an effect"),
        "cache.measure" => ("Measured the video formats", "measure the video formats"),
        "proxy.try" => ("Tried the format of proxies", "try the format of proxies"),
        "cache.prepare" => (
            "Prepared the montage for playback",
            "prepare the montage for playback",
        ),
        "physics.keep" => ("Kept the calculated physics", "keep the calculated physics"),
        "physics.forget" => ("Removed the kept physics", "remove the kept physics"),
        "physics.move" => (
            "Brought the kept physics to the project file",
            "bring the kept physics to the project file",
        ),
        "sound.hear" => ("Listened to a sound", "listen to a sound"),
        "cache.forget" => (
            "Called off a part waiting to be prepared",
            "call off a part waiting to be prepared",
        ),
        "cache.clear" => ("Cleared part of the cache", "clear part of the cache"),
        "cache.tidy" => ("Tidied the cache", "tidy the cache"),
        "speech.transcribe" => ("Transcribed the speech", "transcribe the speech"),
        "speech.stop" => ("Stopped transcribing", "stop transcribing"),
        "voice.clean" => ("Cleaned a voice", "clean a voice"),
        "voice.record" => ("Started a voice recording", "start a voice recording"),
        "voice.stop" => ("Stopped the voice recording", "stop the voice recording"),
        "voice.find_unfinished" => (
            "Looked for unfinished recordings",
            "look for unfinished recordings",
        ),
        "voice.restore" => ("Restored a voice recording", "restore a voice recording"),
        "tracking.attach" => (
            "Attached something to the picture",
            "attach clips and effects to the picture",
        ),
        "voice.discard" => (
            "Moved a voice recording to the trash",
            "move a voice recording to the trash",
        ),
        "voice.set_aside" => (
            "Set a restored voice recording aside",
            "set a restored voice recording aside",
        ),
        "color.match" => ("Matched the color of a clip", "match the color of a clip"),
        "media.import" => ("Added files", "add files"),
        "drawing.import" => ("Added a drawing", "add a drawing"),
        "drawing.refresh" => (
            "Updated a graphic from its file",
            "update a graphic from its file",
        ),
        "table.import" => ("Added a table", "add a table"),
        "table.refresh" => (
            "Updated a table from its file",
            "update a table from its file",
        ),
        "captions.export" => ("Saved subtitles to a file", "save subtitles to a file"),
        "tracking.object.search" => ("Looked for an object", "look for an object"),
        "tracking.object.repair" => ("Fixed the path of an object", "fix the path of an object"),
        "tracking.object.track_again" => (
            "Tracked an object again in the new video",
            "track an object again in the new video",
        ),
        "tracking.surface.cover" => ("Studied a surface", "study a surface"),
        "stabilize.study" => ("Studied the camera", "study the camera"),
        "masks.cut_out" => ("Cut out an object", "cut out an object"),
        "masks.pick" => ("Picked an object to cut out", "pick an object to cut out"),
        "settings.set" => ("Changed the editor settings", "change the editor settings"),
        "settings.reset" => ("Reset some editor settings", "reset some editor settings"),
        "variant.make" => ("Made a variant", "make a variant"),
        "variant.rename" => ("Renamed a variant", "rename a variant"),
        "variant.remove" => ("Deleted a variant", "delete a variant"),
        "variant.choose" => ("Switched to another variant", "switch to another variant"),
        "variant.accept" => ("Took changes from a variant", "take changes from a variant"),
        "history.revert" => ("Took back an earlier edit", "take back an earlier edit"),
        "window.point_at" => ("Pointed at something", "point at something"),
        "player.play" => ("Started playback", "start playback"),
        "player.pause" => ("Stopped playback", "stop playback"),
        "player.seek" => ("Moved the playhead", "move the playhead"),
        "shelf.put" => return on_shelf(format!("Saved {thing}"), "save"),
        "shelf.rename" => return on_shelf(format!("Renamed {thing}"), "rename"),
        "shelf.remove" => return on_shelf(format!("Removed {thing}"), "remove"),
        "shelf.import" => return on_shelf(format!("Added {thing}"), "add"),
        "shelf.export" => {
            return on_shelf(format!("Copied {thing} to a folder"), "copy to a folder");
        }
        _ => return None,
    };
    Some((done.into(), asked.into()))
}

/// Вещь с этой полки, какой её зовут в окне.
const fn thing(shelf: ShelfName) -> &'static str {
    match shelf {
        ShelfName::EffectPresets => "a preset",
        ShelfName::Curves => "a curve",
        ShelfName::TitleStyles => "a title style",
        ShelfName::Effects => "an effect",
        ShelfName::Luts => "a LUT",
        ShelfName::Templates => "a template",
        ShelfName::Fonts => "a font",
        _ => "something of yours",
    }
}
