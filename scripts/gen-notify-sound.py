"""Генерация звука уведомления WaterDelivery (water drop + soft two-note chime).

Usage: python scripts/gen-notify-sound.py <output.wav>
"""
import math
import sys
import wave

import numpy as np

SR = 44100
DUR = 0.92


def add(buf, start, sig):
    i0 = int(round(start * SR))
    n = min(len(sig), len(buf) - i0)
    if n > 0:
        buf[i0 : i0 + n] += sig[:n]


def bubble(buf, f0, f1, chirp_tau, decay, dur, amp, start, harm=0.16):
    tt = np.arange(int(dur * SR), dtype=np.float64) / SR
    freq = f0 + (f1 - f0) * (1.0 - np.exp(-tt / chirp_tau))
    phase = 2.0 * math.pi * np.cumsum(freq) / SR
    env = (1.0 - np.exp(-tt / 0.0018)) * np.exp(-tt / decay)
    fade = np.minimum(1.0, (dur - tt) / 0.012)
    sig = amp * env * fade * (np.sin(phase) + harm * np.sin(2.0 * phase + 0.35))
    add(buf, start, sig)


def chime(buf, freq, decay, dur, amp, start):
    tt = np.arange(int(dur * SR), dtype=np.float64) / SR
    w = 2.0 * math.pi * freq * tt
    env = (1.0 - np.exp(-tt / 0.004)) * np.exp(-tt / decay)
    fade = np.minimum(1.0, (dur - tt) / 0.05)
    sig = amp * env * fade * (
        np.sin(w)
        + 0.26 * np.sin(2.004 * w + 0.3) * np.exp(-tt / (decay * 0.45))
        + 0.08 * np.sin(3.012 * w + 0.1) * np.exp(-tt / (decay * 0.25))
    )
    add(buf, start, sig)


def main():
    out_path = sys.argv[1] if len(sys.argv) > 1 else "water_notify.wav"
    buf = np.zeros(int(DUR * SR), dtype=np.float64)
    # Две капли: основной «бульк» и тихий отклик чуть выше.
    bubble(buf, 470.0, 1320.0, chirp_tau=0.024, decay=0.050, dur=0.17, amp=0.82, start=0.0)
    bubble(buf, 780.0, 1900.0, chirp_tau=0.016, decay=0.036, dur=0.12, amp=0.42, start=0.082)
    # Мягкий двухнотный отклик E6 -> A6.
    chime(buf, 1318.51, decay=0.115, dur=0.42, amp=0.25, start=0.165)
    chime(buf, 1760.00, decay=0.175, dur=0.60, amp=0.31, start=0.252)
    # Лёгкое «эхо» для воздуха, не размывает атаку.
    echo = np.zeros_like(buf)
    d = int(0.105 * SR)
    echo[d:] = buf[:-d] * 0.13
    d2 = int(0.210 * SR)
    echo[d2:] += buf[:-d2] * 0.045
    buf += echo
    # Спектральная чистка: убрать инфраниз и шум выше 10 кГц.
    spec = np.fft.rfft(buf)
    freqs = np.fft.rfftfreq(len(buf), 1.0 / SR)
    hp = 1.0 / (1.0 + (130.0 / np.maximum(freqs, 1.0)) ** 4)
    lp = 1.0 / (1.0 + (freqs / 10500.0) ** 6)
    buf = np.fft.irfft(spec * hp * lp, n=len(buf))
    # Хвост в ноль, нормализация.
    tail = int(0.055 * SR)
    buf[-tail:] *= np.linspace(1.0, 0.0, tail)
    peak = float(np.max(np.abs(buf)))
    if peak > 0:
        buf *= 0.86 / peak
    pcm = np.clip(np.round(buf * 32767.0), -32768, 32767).astype("<i2")
    with wave.open(out_path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(pcm.tobytes())
    rms = math.sqrt(float(np.mean(buf * buf)))
    print(f"wrote {out_path}: {len(buf)/SR:.3f}s peak={peak:.3f} rms={rms:.3f}")


if __name__ == "__main__":
    main()
