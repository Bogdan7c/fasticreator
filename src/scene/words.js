// Слова, которыми говорит сценарий сцены. Каждое лишь записывает шаг: всё собирает и проверяет редактор.
// Места считаются в пикселях проекта от середины кадра, x вправо, y вниз. Время — в секундах; у ключей
// и движений — от начала клипа.
const { steps, scene, rect, ellipse, polygon, star, callout, line, arrow, pen, text, file, svg,
    graphic, group } = (() => {
    const steps = [];
    let made = 0;

    // Строка сценария, которая сделала шаг: на неё укажет ошибка, найденная уже редактором.
    const place = () => {
        const found = /scene-script:(\d+)/.exec(new Error().stack);
        return found ? Number(found[1]) : null;
    };
    const put = (step) => { steps.push({ line: place(), ...step }); };

    // Ручки в редакторе зовутся outline_width, а в сценарии привычнее outlineWidth: годится и так, и так.
    const named = (options) => {
        const pairs = Object.entries(options).filter(([, value]) => value !== undefined);
        return Object.fromEntries(pairs.map(([key, value]) => [snake(key), value]));
    };
    const snake = (name) => name.replace(/[A-Z]/g, (letter) => "_" + letter.toLowerCase());
    const idOf = (thing, what) => {
        if (!(thing instanceof Made)) throw new Error(`${what} must be something the script has made`);
        return thing.id;
    };

    class Made {
        constructor(step) {
            this.id = ++made;
            put({ id: this.id, ...step });
        }
    }

    // Предмет, за которым следит трекер.
    class Tracked extends Made {}

    class Clip extends Made {
        // Появление и уход: enter("pop", { length: 0.6, by: "letter", order: "random", bounce: 40 })
        enter(preset, options = {}) { return this.#put({ do: "move", edge: "in", preset, options: named(options) }); }
        leave(preset, options = {}) { return this.#put({ do: "move", edge: "out", preset, options: named(options) }); }
        // Движение всё время: during("pulse", { strength: 30, period: 1 })
        during(kind, options = {}) { return this.#put({ do: "during", kind, options: named(options) }); }
        // Ключ: key("rotation", 0.5, 90, "smooth"). Плавность — до следующего ключа.
        key(knob, at, value, ease = "smooth") {
            return this.#put({ do: "key", knob: snake(knob), at, value, ease });
        }
        // Несколько ключей сразу: keys("opacity", { 0: 0, 0.5: 100 }, "linear")
        keys(knob, values, ease = "smooth") {
            const times = Object.keys(values).map(Number).sort((one, other) => one - other);
            for (const at of times) this.key(knob, at, values[at], ease);
            return this;
        }
        // Другие значения тех же ручек, что даются при создании.
        set(options) { return this.#put({ do: "set", options: named(options) }); }
        belongsTo(parent) { return this.#put({ do: "belong", parent: idOf(parent, "the parent") }); }
        // Фигура облегает один или несколько титров.
        // Последним можно дать { padding: [x, y] }.
        fits(...titles) {
            const last = titles.at(-1);
            const isOptions = last !== undefined && !(last instanceof Made) && !Array.isArray(last);
            if (isOptions) this.set(titles.pop());
            return this.#put({ do: "fit", titles: titles.flat().map((title) => idOf(title, "every title")) });
        }
        // Клип виден только внутри другого.
        insideOf(mask, { reads = null, invert = false } = {}) {
            return this.#put({ do: "mask", mask: idOf(mask, "the mask"), reads, invert });
        }
        // Предмет в этом видео: box — [x, y, ширина, высота] в кадре, time — секунда монтажа.
        track(box, { time = 0 } = {}) { return new Tracked({ do: "track", clip: this.id, box, at: time }); }
        // Клип, а у линии один её конец, едет за предметом.
        follows(object, { end = null, time = 0 } = {}) {
            return this.#put({ do: "follow", object: idOf(object, "the object"), end, at: time });
        }
        #put(step) {
            put({ clip: this.id, ...step });
            return this;
        }
    }

    const shape = (kind) => (options = {}) => new Clip({ do: "shape", kind, options: named(options) });
    const between = (kind) => (from, to, options = {}) =>
        new Clip({ do: "shape", kind, options: named({ ...options, from, to }) });
    const gather = (as) => (clips, options = {}) => new Clip({
        do: "gather",
        as,
        clips: clips.flat(Infinity).map((clip) => idOf(clip, `everything in a ${as}`)),
        options: named(options),
    });

    return {
        steps,
        scene: (options) => put({ do: "scene", options: named(options) }),
        rect: shape("rectangle"),
        ellipse: shape("ellipse"),
        polygon: shape("polygon"),
        star: shape("star"),
        callout: shape("callout"),
        line: between("line"),
        arrow: between("arrow"),
        // Точка — [x, y] или { at, in, out } с усами; smooth сам проводит плавный путь через точки.
        pen: (points, options = {}) => {
            const { smooth = false, ...rest } = options;
            return new Clip({ do: "pen", points: smooth ? smoothed(points, rest.closed) : points, options: named(rest) });
        },
        text: (words, options = {}) => new Clip({ do: "text", text: String(words), options: named(options) }),
        file: (path, options = {}) => new Clip({ do: "file", path, options: named(options) }),
        svg: (path, options = {}) => new Clip({ do: "svg", path, options: named(options) }),
        graphic: gather("graphic"),
        group: gather("group"),
    };

    // Усы вдоль хорды между соседями (Кэтмелл — Ром): кривая проходит через каждую точку.
    function smoothed(points, closed) {
        const last = points.length - 1;
        const near = (index) => closed
            ? points[(index + points.length) % points.length]
            : points[Math.min(Math.max(index, 0), last)];
        return points.map((at, index) => {
            const [before, after] = [near(index - 1), near(index + 1)];
            const pull = [0, 1].map((axis) => (after[axis] - before[axis]) / 6);
            const isEnd = !closed && (index === 0 || index === last);
            return isEnd ? { at } : { at, in: pull.map((part) => -part), out: pull };
        });
    }
})();
