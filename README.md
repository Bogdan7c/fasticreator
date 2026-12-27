<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/branding/fasticreator/fasticreator.svg">
    <img src="docs/branding/fasticreator/fasticreator-dark.svg" alt="Fasticreator logo: a crab holding a keyframe, with a timeline on its shell" width="150">
  </picture>
</p>

<h1 align="center">Fasticreator</h1>

<p align="center">
  <b>Editing, motion graphics, color and physics on one timeline. Frames never leave video memory.</b><br>
  Its own engine in Rust and Vulkan. Free and open, all of it, under MIT.
</p>

<p align="center"><a href="README.ru.md">Русский</a> · <a href="#try-it">Try it</a> · <a href="docs/roadmap.md">Roadmap</a> · <a href="docs/core/plan.md">What is being built now</a></p>

<p align="center"><img src="docs/assets/window.png" alt="Fasticreator window: letters have fallen onto a shelf, a fire burns next to them" width="900"><br>
  <sub>There is not a single video file here: the mountains, the title, the falling letters and the fire are made in the editor itself.</sub></p>

> **Early development.** Linux only, built from source, and the project format still changes. Too early for client work, a great time to look around and break things.

## How it started

In September 2026 I wanted something simple: my own CapCut on Linux. For the first weeks the project honestly was a copy: I matched
paddings and icons against the original pixel by pixel, and the commit history shows it. Then I tried to transplant the engine of my own
player into it, and it did not take.

On December 21 I cut out everything inside, kept only the window and started the engine over, on FFmpeg and Vulkan. Almost everything
described below appeared after that day: editing in the spirit of Final Cut, color with an eye on DaVinci, graphics with an eye on After
Effects, and then real physics — ropes, cloth, water and smoke right on the timeline. Nothing is left of the copy: the interface is
redone, the icons are replaced, the name is new.

The goal is different now: not to repeat one of the leaders, but to make jumping between them unnecessary.

I am not a programmer. I decide what the editor should be, and AI agents, Claude and Codex, write the code. The history is open in full,
with its mistakes, dead ends and rewrites, so you can see how far this way of working can go.

## What it does today

**Editing.** Tracks where clips close gaps by themselves, compound clips, speed curves, transitions, proxies and a render cache. One edit
lives in several frame formats, so the horizontal and vertical versions never drift apart.

**Editing by text.** Speech is recognized on your computer. Cut words and the video is cut, pauses are found for you, and captions are
made from the same speech.

**Motion graphics.** Titles animated by letter and word, shapes and a pen, SVG, charts from tables, copies along a grid, a circle or a
line. Any knob can be driven by keyframes, your hand, sound, another knob or a formula. A graphic of your own can be saved as a template
file with only the knobs you chose to show.

**Physics.** Any clip, even single letters of a title, can become rigid, soft, cloth or breakable. There are ropes, springs, joints,
wind, water, sand, snow, smoke and fire. All of it is computed on the graphics card and plays along with the video.

**Color.** Camera log profiles, wheels, curves, color range edits, LUTs, scopes, matching to a reference.

**Tracking and cutouts.** Objects, faces and flat surfaces; put a picture on a wall or a screen in the shot. Stabilization, background
removal, a title behind a person.

**Sound.** Tracks with roles, music that ducks under a voice, voice cleanup, loudness for a platform.

**Effects you can write yourself.** An effect is a folder with a description and a WGSL shader. Save the file and the picture updates.

**Export** to MP4, MOV and MKV, with H.264, HEVC and AV1 encoded on the graphics card.

## How it works

The graphics card decodes video, applies effects, computes physics and draws the window; the processor only hands out the work. That is
why 4K plays on integrated laptop graphics: the editor is developed on a Radeon 780M. Neural networks run on the card through Vulkan too,
without CUDA or Python. Nothing is sent to a cloud; large models are downloaded once, and only when you press the button.

More: [engine](docs/media-engine.md), [graphics card](docs/gpu.md), [effects](docs/effects.md), [physics](docs/physics-on-card.md),
[editing and keys](docs/editing.md). The interface is in English; documents and code comments are in Russian.

## Try it

You need Linux, a graphics card with Vulkan and VAAPI, FFmpeg 9.1 and [rustup](https://rustup.rs). Tested on a Radeon 780M and an
Arch-based system; other cards have not been tried yet.

```sh
# Arch Linux, CachyOS, Manjaro
sudo pacman -S --needed base-devel clang cmake git rustup ffmpeg alsa-lib fontconfig wayland libxkbcommon vulkan-icd-loader

git clone https://github.com/Bogdan7c/fasticreator && cd fasticreator
cargo run --release
```

`cargo run --release -- --fixture demo` opens a sample edit. For a desktop shortcut and icon, run `packaging/linux/install.sh` after
`cargo build --release`.

Projects are saved as `.fcreator`. Files from the former names, OpenCut and Fasticut (`.ocut` and `.fcut`), still open.

## What is next

A single core is being built now: everything the window can do becomes available to programs and the command line, projects get branches,
and the editor gets a flight recorder that can explain why a frame stuttered. After that come depth and a camera, 3D models and
modeling, and then control by AI agents. [The whole plan](docs/roadmap.md) (in Russian).

Found a bug or have an idea? [Open an issue](https://github.com/Bogdan7c/fasticreator/issues), in English or Russian. There is one check
to run before changing code: `cargo xtask check` ([what it does](docs/core/checks.md)).

By the same author: [Fastiplayer](https://github.com/Bogdan7c/fastiplayer), a fast media player for Linux.

## License

The code is under [MIT](LICENSE), with no paid features. Whatever you make in the editor is yours: sell it or make it for clients. That
is why the models enabled by default allow commercial use; the others carry a warning and are installed only if you choose them.
Third-party weights, fonts and icons are listed in [THIRD_PARTY.md](THIRD_PARTY.md).

CapCut, Final Cut, DaVinci and After Effects are trademarks of their owners. Fasticreator is not affiliated with them.
