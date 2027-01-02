# What reviews of this repository must look for

Read `AGENTS.md` first. On top of ordinary bugs, check every change for the points below.

## Hardcoded choices

The owner's philosophy is "build it yourself": people choose, the program offers good defaults.

Report as a finding every new or changed literal (number, string, enum value, fixed list) that decides something a user could reasonably want different:

- thresholds and "smart" criteria, delays, timeouts visible to the user, retention periods;
- limits, counts, lengths, sizes, strides, look-ahead, how much disk, memory or card time may be used;
- formats, codecs, containers, bitrates, quality steps, model names, languages;
- things that happen by themselves and cannot be switched off;
- closed lists where the engine supports more (for example, encoders of FFmpeg).

For each finding name the literal, what the user cannot change because of it, and where it belongs: Settings window or panel plus `workspace.toml`, expert key in `workspace.toml`, `src/config.rs` / theme, or the project document.

Do not report: format versions, protocol names, math and color standards, memory safety limits, test data, or constants whose comment explains why they are not a setting. A constant without such a comment is a finding.

Also report: a default written in two places, an engine crate that reads settings itself, a setting without limits or without a test that it changes behavior, and a control with nothing behind it.

## Five mistakes we do not repeat

Read the section of the same name in `AGENTS.md` and go through the change point by point. Report as a finding:

- a check, then a wait (a lock, a channel, a process, a network, a person, the next frame), then a step that cannot be undone, with no second check after the wait;
- an error, a closed channel, an unknown or unfinished state that ends up in the same branch as success, silence or "unchanged"; a wait without an end;
- one fact kept in two places, or a screen that shows something other than what the core acts on;
- a test that would stay green if the action did the wrong thing, to the wrong object, twice or not at all; a long job that is never interrupted in its tests; a stand that is kinder than the real program;
- an accepted click whose order, stop or confirmation waits for the next frame;
- a path, number or name taken for the thing itself after a wait;
- a change of one part of a combined state that resets or widens another part.

For code that saves or deletes work, changes rights or opens a device, also go through the ten questions in `docs/core/review-loop.md`, each to the end.

## Other house rules worth a finding

- Processor work or uploads per frame that grow with the number of pixels, copies, points or particles without a measurement and a reason; results read back from the video card with no consumer on the processor; a tuned threshold that picks where to compute (AGENTS.md, "GPU-first, CPU-orchestrated").
- Frames that leave the video card without the owner's explicit choice.
- Export that uses proxies, render cache or anything else made ahead (filled edges are the only exception: they are part of the picture).
- Silent errors, positional `bool` arguments, files growing past 700-800 lines.
