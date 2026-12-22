"""Готовит веса очистки голоса и эталон для проверки.

Источник: DeepFilterNet3 (Hendrik Schröter, лицензия MIT или Apache-2.0),
https://github.com/Rikorose/DeepFilterNet/raw/main/models/DeepFilterNet3_onnx.tar.gz
sha256 c94d91f70911001c946e0fabb4aa9adc37045f45a03b56008cb0c8244cb63616

    python convert.py <папка с enc.onnx, erb_dec.onnx, df_dec.onnx>

Нужны пакеты onnx, onnxruntime, numpy и safetensors. Запускается только при смене модели:
редактор читает готовые файлы и ни Python, ни процессорный запуск сети не использует.
"""
import pathlib
import sys

import numpy as np
import onnx
import onnxruntime
from onnx import numpy_helper
from safetensors.numpy import save_file

HERE = pathlib.Path(__file__).parent
RATE, WINDOW, HOP = 48000, 960, 480
BINS, BANDS, DEEP_BINS, ORDER, LOOKAHEAD = 481, 32, 96, 5, 2
MEMORY = 0.99  # Насколько медленно привыкает нормализация: exp(-0.01 с / 1 с) до сотых.


def read_layers(folder, name):
    """Слои сети с весами, по порядку: [(вид, [массивы весов], атрибуты)]."""
    graph = onnx.load(str(folder / f"{name}.onnx")).graph
    known = {item.name: numpy_helper.to_array(item) for item in graph.initializer}
    for node in graph.node:
        if node.op_type == "Constant":
            for attribute in node.attribute:
                if attribute.name == "value":
                    known[node.output[0]] = numpy_helper.to_array(attribute.t)
    wanted = {"Conv", "ConvTranspose", "Einsum", "GRU"}
    return [
        (node.op_type, [known[i] for i in node.input if i in known])
        for node in graph.node
        if node.op_type in wanted
    ]


def convert(folder):
    """Раскладывает веса по понятным именам. Порядок имён повторяет порядок слоёв."""
    names = {
        "enc": """erb0 erb1.depth erb1.point erb2.depth erb2.point erb3.depth erb3.point
            deep0.depth deep0.point deep1.depth deep1.point deep_embed
            gru_in gru gru_out""",
        "erb_dec": """gru_in gru1 gru2 gru_out skip3 up3.depth up3.point skip2 up2.depth up2.point
            skip1 up1.depth up1.point skip0 mask""",
        "df_dec": "gru_in gru1 gru2 skip path.time path.point coefficients",
    }
    weights = {}
    for part, listing in names.items():
        layers, labels = read_layers(folder, part), listing.split()
        assert len(layers) == len(labels), (part, len(layers), len(labels))
        for (kind, arrays), label in zip(layers, labels):
            name = f"{part}.{label}"
            if kind == "Einsum":
                # btgi,gih->btgh: веса одного выхода должны лежать подряд.
                weights[f"{name}.weight"] = arrays[0].transpose(0, 2, 1)
            elif kind == "GRU":
                inputs, hidden, bias = (array[0] for array in arrays[:3])
                size = hidden.shape[1]
                weights[f"{name}.input"] = inputs.reshape(3, size, -1)
                weights[f"{name}.hidden"] = hidden.reshape(3, size, size)
                weights[f"{name}.bias"] = bias.reshape(2, 3, size)
            else:
                weight = arrays[0]
                if weight.shape[2:] == (1, 1) and weight.shape[1] % 8 == 0:
                    # Свёртка в одну точку — обычный линейный слой. Он читает по восемь весов.
                    weight = weight[None, :, :, 0, 0]
                weights[f"{name}.weight"] = weight
                if len(arrays) > 1:
                    weights[f"{name}.bias"] = arrays[1]
    # Копия обязательна: save_file пишет память массива, не замечая перестановки осей.
    return {name: np.ascontiguousarray(array, np.float16) for name, array in weights.items()}


def band_sizes():
    """Сколько полос спектра в каждой полосе слуха."""
    to_erb = lambda f: 9.265 * np.log(1 + f / (24.7 * 9.265))
    to_hz = lambda e: 24.7 * 9.265 * (np.exp(e / 9.265) - 1)
    step, previous, borrowed, sizes = to_erb(RATE / 2) / BANDS, 0, 0, []
    for index in range(1, BANDS + 1):
        edge = int(round(to_hz(index * step) / (RATE / WINDOW)))
        size = edge - previous - borrowed
        borrowed = max(0, 2 - size)
        sizes.append(max(2, size))
        previous = edge
    sizes[-1] += BINS - sum(sizes)
    return sizes


def enhance(folder, samples):
    """Эталонная очистка целиком на процессоре: нужна только для сверки."""
    slope = np.sin(0.5 * np.pi * (np.arange(WINDOW) + 0.5) / HOP)
    window = np.sin(0.5 * np.pi * slope**2)
    sizes = band_sizes()
    edges = np.cumsum([0] + sizes)
    padded = np.concatenate([np.zeros(HOP), samples])
    count = len(samples) // HOP
    frames = np.stack([padded[t * HOP : t * HOP + WINDOW] * window for t in range(count)])
    spectrum = np.fft.rfft(frames) / WINDOW
    power = np.abs(spectrum) ** 2
    level = [power[:, a:b].mean(1) for a, b in zip(edges, edges[1:])]
    level = 10 * np.log10(np.stack(level, 1) + 1e-10)
    mean, unit = np.linspace(-60, -90, BANDS), np.linspace(0.001, 0.0001, DEEP_BINS)
    erb, deep = np.zeros((count, BANDS), np.float32), np.zeros((count, DEEP_BINS), np.complex64)
    for t in range(count):
        mean = level[t] * (1 - MEMORY) + mean * MEMORY
        unit = np.abs(spectrum[t, :DEEP_BINS]) * (1 - MEMORY) + unit * MEMORY
        erb[t], deep[t] = (level[t] - mean) / 40, spectrum[t, :DEEP_BINS] / np.sqrt(unit)

    def run(part, **inputs):
        path = str(folder / f"{part}.onnx")
        session = onnxruntime.InferenceSession(path, providers=["CPUExecutionProvider"])
        return dict(zip([o.name for o in session.get_outputs()], session.run(None, inputs)))

    enc = run("enc", feat_erb=erb[None, None], feat_spec=np.stack([deep.real, deep.imag])[None])
    mask = run("erb_dec", **{k: enc[k] for k in ("emb", "e3", "e2", "e1", "e0")})["m"][0, 0]
    # Ответ сети относится к ряду LOOKAHEAD назад. Так же, ряд за рядом, она работает вживую.
    later = lambda a: np.concatenate([a[LOOKAHEAD:], np.zeros((LOOKAHEAD, *a.shape[1:]), a.dtype)])
    mask = later(mask)
    taps = run("df_dec", emb=enc["emb"], c0=enc["c0"])["coefs"].reshape(count, DEEP_BINS, ORDER, 2)
    taps = later(taps[..., 0] + 1j * taps[..., 1])
    result = spectrum * np.repeat(mask, sizes, axis=1)
    edge = np.zeros((ORDER // 2, DEEP_BINS))
    around = np.concatenate([edge, spectrum[:, :DEEP_BINS], edge])
    result[:, :DEEP_BINS] = sum(around[k : k + count] * taps[:, :, k] for k in range(ORDER))
    pieces = np.fft.irfft(result, n=WINDOW) * WINDOW * window
    output = np.zeros(HOP * (count + 1))
    for t in range(count):
        output[t * HOP : t * HOP + WINDOW] += pieces[t]
    return output[HOP:]


def spoken_like(seconds):
    """Подобие речи: гудящий голос с гласными, паузы и шум. Настоящих записей в проекте нет."""
    random = np.random.default_rng(7)
    time = np.arange(int(seconds * RATE)) / RATE
    pitch = 120 + 25 * np.sin(2 * np.pi * 0.7 * time)
    phase = 2 * np.pi * np.cumsum(pitch) / RATE
    first, second = 550 + 250 * np.sin(2 * np.pi * 1.3 * time), 1500 + 600 * np.sin(5 * time)
    voice = np.zeros_like(time)
    for harmonic in range(1, 40):
        pitchy = harmonic * pitch
        gain = np.exp(-(((pitchy - first) / 180) ** 2)) + 0.5 * np.exp(-(((pitchy - second) / 250) ** 2))
        voice += gain * np.sin(harmonic * phase)
    voice *= np.clip(4 * np.sin(2 * np.pi * 1.1 * time) + 1, 0, 1)
    noise = random.normal(size=time.size) * 0.03 + 0.03 * np.sin(2 * np.pi * 100 * time)
    return 0.3 * voice / np.abs(voice).max() + noise


def main():
    folder = pathlib.Path(sys.argv[1])
    note = {"source": "DeepFilterNet3 by Hendrik Schroeter, MIT OR Apache-2.0"}
    save_file(convert(folder), HERE / "weights.safetensors", note)
    # Хвост тишины нужен, чтобы сеть успела ответить на последний ряд.
    noisy = spoken_like(3.0).astype(np.float16)
    clean = enhance(folder, np.concatenate([noisy.astype(np.float64), np.zeros(HOP * 8)]))
    pair = {"noisy": noisy, "clean": clean[: noisy.size].astype(np.float16)}
    save_file(pair, HERE.parents[1] / "tests" / "voice_reference.safetensors")


main()
