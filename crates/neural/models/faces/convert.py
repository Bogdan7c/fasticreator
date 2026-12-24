"""Веса YuNet (face_detection_yunet_2023mar.onnx) → weights.safetensors.

    python -I convert.py face_detection_yunet_2023mar.onnx

Файл разбирается как данные, ничего из него не исполняется. Нужны numpy и safetensors.

- Имена слоёв понятные: `stem`, `stage.N.M`, `neck.N`, `head.N`; у каждого звена две свёртки, `point` и `near`.
- Сеть училась на порядке «синий, зелёный, красный»; первый слой переставлен под обычный.
- Четыре ответа каждого уровня (лицо, уверенность, рамка, пять точек) сложены в один слой из шестнадцати каналов.
"""
import pathlib
import sys

import numpy as np
from safetensors.numpy import save_file


def number(data, at):
    shift = value = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 127) << shift
        shift += 7
        if byte < 128:
            return value, at


def numbers(data):
    at = 0
    while at < len(data):
        value, at = number(data, at)
        yield value


def fields(data):
    """Поля сообщения protobuf: номер и содержимое."""
    at = 0
    while at < len(data):
        key, at = number(data, at)
        kind = key & 7
        if kind == 0:
            value, at = number(data, at)
        else:
            size, at = number(data, at) if kind == 2 else ({1: 8, 5: 4}[kind], at)
            value, at = data[at : at + size], at + size
        yield key >> 3, value


def tensor(data):
    axes, name, raw = [], "", b""
    for field, value in fields(data):
        if field == 1:
            # Размеры лежат либо по одному, либо подряд одной строкой.
            axes.extend([value] if isinstance(value, int) else numbers(value))
        elif field == 8:
            name = value.decode()
        elif field == 9:
            raw = value
    return name, axes, raw


def convolutions(path):
    """Свёртки в порядке счёта: веса и сдвиги."""
    graph = next(value for field, value in fields(path.read_bytes()) if field == 7)
    known, layers = {}, []
    for field, value in fields(graph):
        if field == 5:
            name, axes, raw = tensor(value)
            known[name] = (axes, raw)
    for field, value in fields(graph):
        if field != 1:
            continue
        inputs = [text.decode() for part, text in fields(value) if part == 1]
        kind = next(text.decode() for part, text in fields(value) if part == 4)
        if kind == "Conv":
            pair = [np.frombuffer(known[name][1], np.float32).reshape(known[name][0]) for name in inputs[1:]]
            layers.append(pair)
    return layers


def main():
    layers = iter(convolutions(pathlib.Path(sys.argv[1])))
    weights = {}

    def put(name, pair):
        for part, numbers in zip(("weight", "bias"), pair):
            weights[f"{name}.{part}"] = np.ascontiguousarray(numbers).astype(np.float16)

    window, shift = next(layers)
    put("stem", (window[:, ::-1], shift))
    units = [f"stage.{stage}.{unit}" for stage in range(6) for unit in range(1 if stage == 0 else 2)]
    # Шея собирается от мелкой картинки к подробной.
    for unit in units + ["neck.2", "neck.1", "neck.0"]:
        put(f"{unit}.point", next(layers))
        put(f"{unit}.near", next(layers))
    # В файле ответы идут по видам, а внутри вида по уровням.
    heads = [[(next(layers), next(layers)) for _ in range(3)] for _ in ("face", "box", "sure", "marks")]
    face, box, sure, marks = heads
    for level in range(3):
        kinds = [kind[level] for kind in (face, sure, box, marks)]
        for place, part in enumerate(("point", "near")):
            pair = [np.concatenate([kind[place][half] for kind in kinds]) for half in (0, 1)]
            put(f"head.{level}.{part}", pair)
    assert next(layers, None) is None, "в файле остались лишние слои"
    save_file(weights, pathlib.Path(__file__).with_name("weights.safetensors"))
    print(len(weights), sum(numbers.size for numbers in weights.values()))


main()
