# Scene scripts

A script is plain JavaScript without network, disk or clock. `Math.random()` gives the same numbers every time.

    fasticreator --build-scene scene.js project.fcreator

Every wrong step is reported at once, with its line. What is made later lies above what was made earlier.

- Places and sizes are pixels of the project, counted from the middle of the frame: x to the right, y down.
- Times are seconds. `start` counts from the beginning of the video; times inside `key`, `keys` and motions count
  from the beginning of the clip.
- Colors are "#rgb", "#rrggbb" or "#rrggbbaa". A gradient is a list of colors, or of [share, color] pairs.
- Names may be written as `outline_width` or `outlineWidth`.

## Making things

- `scene({ width, height, fps, length })` goes first. `length` is how long a clip lasts when it does not say.
- `rect(o)`, `ellipse(o)`, `polygon(o)`, `star(o)`, `callout(o)`: shapes.
- `line([x, y], [x, y], o)`, `arrow([x, y], [x, y], o)`: from one point to another.
- `pen([[x, y], ...], o)`: a path through points. `smooth: true` bends it, `closed: true` closes it. A point may
  also be `{ at, in, out }` with handles counted from the point.
- `text("words", o)`, `svg("logo.svg", o)`, `file("video.mp4", o)`: paths count from the script. `svg` takes
  `share`, percent of the frame it fills; `file` takes `from`, the second of the file to begin with.
- `graphic([clips], o)` folds clips into one; change its parts before folding. `group([clips], o)` only moves them
  together.

## Options of every clip

- `start`, `length`: when it is on screen.
- `at`: [x, y], where its middle stands. For lines and paths it moves the points you gave. For a text with
  `align: "left"` or "right" it is the left or the right edge of the letters, so lines of text line up by equal x.
- `pivot`: [x, y] from its middle: this point stands at `at`, and the clip turns and grows around it. A bar that
  grows upwards has its pivot at the bottom: `pivot: [0, height / 2]`.
- `scale` and `opacity` in percent, `rotation` in degrees clockwise.

Shapes also take short words: `size: [width, height]`, `fill` with a color, a list of colors or "none", `line` with
a color or a list of colors (this turns the outline on), `dashes: [dash, gap]`, `round: true`.

## Moving things

Each of these returns the clip, so they can be chained.

- `.enter(name, o)`, `.leave(name, o)`: how it comes and goes. `.during(name, o)`: what it does meanwhile.
- `.key(option, time, value, ease)`: one key. `.keys(option, { 0: a, 1.5: b }, ease)`: several. Works for `at`,
  `scale`, `rotation`, `opacity` and for options of the shape or the text, including `fill` and `line`.
- Ease is "linear", "smooth" (usual), "smooth_start", "smooth_finish", "hold" or [x1, y1, x2, y2] like CSS
  cubic-bezier. It works from this key to the next one.
- A shape turns into another one smoothly by keys on `kind`: `ellipse(o).keys("kind", { 0: "ellipse", 1: "star" })`.
  The options of the later kinds are given after that: `.set({ tips: 6 })`.
- `.set(o)` changes any options of a ready shape or text.

## Tying things together

- `plate.fits(title, ..., { padding: [x, y] })`: a rectangle, ellipse or callout takes the size and the place of all
  these titles together and follows them; `padding` is the air around them. Make the plate before the titles, or it will cover them.
- `clip.belongsTo(parent)`: moves with the parent.
- `clip.insideOf(mask, { reads, invert })`: seen only inside another clip. `reads` is "shape" or "brightness".
- `const thing = video.track([x, y, width, height], { time })`: follows a thing seen in the video at this second.
  `clip.follows(thing, { time })`; for one end of a line `{ end: "start" }` or `{ end: "finish" }`.
