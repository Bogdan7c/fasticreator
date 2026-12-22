"""Крошечный wav2vec 2.0 со случайными весами и ответы исходной программы на нём.

Проверяет, что слои на видеокарте считают то же, что исходная реализация (transformers).
Настоящие веса занимают больше гигабайта и в хранилище кода не лежат.

    python reference.py

Нужны пакеты torch, transformers, numpy и safetensors. Результат — `reference.safetensors` и
`letters.json`.
"""
import json
import pathlib

import numpy as np
import torch
from safetensors.torch import save_file
from transformers import Wav2Vec2Config, Wav2Vec2ForCTC

HERE = pathlib.Path(__file__).parent
WIDTH, HEADS, LAYERS, CHANNELS = 128, 2, 2, 32
LETTERS = ["<pad>", "<unk>", "|", "'", "-", *"абвгдежзийклмнопрстуфхцчшщъыьэюя", *"abcdefghijklmnopqrstuvwxyz"]

torch.manual_seed(1)
config = Wav2Vec2Config(
    vocab_size=len(LETTERS), hidden_size=WIDTH, num_hidden_layers=LAYERS, num_attention_heads=HEADS,
    intermediate_size=WIDTH * 4, conv_dim=[CHANNELS] * 7, feat_extract_norm="layer", conv_bias=True,
    do_stable_layer_norm=True, num_conv_pos_embeddings=128, num_conv_pos_embedding_groups=2,
    pad_token_id=0,
)
model = Wav2Vec2ForCTC(config).eval()
# Обычные начальные веса слишком малы: внимание было бы почти ровным и ошибок не показало бы.
with torch.no_grad():
    for name, weight in model.named_parameters():
        if "_proj.weight" in name or "lm_head.weight" in name:
            weight.mul_(6)
        if "conv_layers" in name and "conv.bias" in name:
            weight.normal_(0, 0.1)
        weight.copy_(weight.half().float())

# 30 секунд плывущих тонов с паузами, как в тесте, и 80 отсчётов тишины: столько нужно окну
# последнего ряда.
time = np.arange(480_000) / 16_000
sound = np.sin(2 * np.pi * (200 + 30 * time) * time) + 0.3 * np.sin(2 * np.pi * 1700 * time)
sound = np.append(sound * (np.mod(time, 3) < 2), np.zeros(80)).astype(np.float32)
with torch.no_grad():
    scores = model(torch.from_numpy(sound)[None]).logits[0].log_softmax(-1)
assert scores.shape[0] == 1500

weights = {name: value.half().clone() for name, value in model.state_dict().items()}
save_file(weights | {"test.scores": scores[::10].half().contiguous()}, HERE / "reference.safetensors")
(HERE / "letters.json").write_text(json.dumps({letter: place for place, letter in enumerate(LETTERS)}, ensure_ascii=False))
print("оценок", scores.shape, "разброс", scores.std())
