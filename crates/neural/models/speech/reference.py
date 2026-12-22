"""Крошечный Whisper со случайными весами и ответы исходной программы на нём.

Проверяет, что слои на видеокарте считают то же, что исходная реализация (transformers).
Настоящие веса занимают гигабайты и в хранилище кода не лежат.

    python reference.py

Нужны пакеты torch, transformers, numpy и safetensors. Результат — `reference.safetensors`.
"""
import pathlib

import numpy as np
import torch
from safetensors.torch import save_file
from transformers import WhisperConfig, WhisperFeatureExtractor, WhisperForConditionalGeneration

HERE = pathlib.Path(__file__).parent
BANDS, WIDTH, HEADS, LAYERS, VOCABULARY, TOKENS = 128, 128, 2, 2, 200, 9

torch.manual_seed(1)
config = WhisperConfig(
    vocab_size=VOCABULARY, num_mel_bins=BANDS, d_model=WIDTH,
    encoder_layers=LAYERS, decoder_layers=LAYERS,
    encoder_attention_heads=HEADS, decoder_attention_heads=HEADS,
    encoder_ffn_dim=WIDTH * 4, decoder_ffn_dim=WIDTH * 4,
    pad_token_id=0, bos_token_id=0, eos_token_id=0, decoder_start_token_id=1,
    suppress_tokens=[], begin_suppress_tokens=[],
)
model = WhisperForConditionalGeneration(config).eval()
# Обычные начальные веса слишком малы: внимание было бы почти ровным и ошибок не показало бы.
with torch.no_grad():
    for name, weight in model.named_parameters():
        if "proj.weight" in name:
            weight.mul_(6)
        weight.copy_(weight.half().float())

# Звук: два плывущих тона с паузой, чтобы сработал порог самого тихого места.
time = np.arange(480_000) / 16_000
sound = 0.3 * np.sin(2 * np.pi * (200 + 30 * time) * time) + 0.1 * np.sin(2 * np.pi * 1700 * time)
sound = (sound * (np.mod(time, 3) < 2)).astype(np.float32)
features = WhisperFeatureExtractor(feature_size=BANDS)(sound, sampling_rate=16_000, return_tensors="pt")
torch.manual_seed(2)
tokens = torch.randint(0, VOCABULARY, (4, TOKENS))
with torch.no_grad():
    heard = model.model.encoder(features.input_features)
    answer = model(encoder_outputs=(heard[0].expand(4, -1, -1),), decoder_input_ids=tokens)

weights = {
    name: value.half().clone() for name, value in model.state_dict().items() if name != "proj_out.weight"
}
save_file(
    weights
    | {
        "test.mel": features.input_features[0, :, ::50].half().contiguous(),
        "test.heard": heard[0][0, ::25].half().contiguous(),
        "test.tokens": tokens.float().half(),
        "test.scores": answer.logits.half().contiguous(),
    },
    HERE / "reference.safetensors",
)
print("рядов", heard[0].shape, "ответов", answer.logits.shape, "разброс", answer.logits.std())
