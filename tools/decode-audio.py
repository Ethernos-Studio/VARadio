#!/usr/bin/env python3
"""Decode any recording into the one format VARadio speaks.

16 kHz, mono, signed 16-bit little-endian, no header. That is exactly what the
simulation's audio path, the WebSocket audio frames, and the browser's
AudioContext all use, so nothing anywhere has to resample.

    python tools/decode-audio.py input.mp3 data/audio/q1asa.s16le

Requires `miniaudio` (pip install miniaudio), which bundles its own decoders:
no ffmpeg, no system codecs.
"""

import sys
from pathlib import Path

SAMPLE_RATE = 16_000


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print(__doc__.strip().splitlines()[0])
        print("usage: python tools/decode-audio.py <input> <output.s16le>")
        return 2

    try:
        import miniaudio
    except ImportError:
        print("miniaudio is missing: pip install miniaudio")
        return 1

    source, target = Path(argv[1]), Path(argv[2])
    decoded = miniaudio.decode_file(
        str(source),
        output_format=miniaudio.SampleFormat.SIGNED16,
        nchannels=1,
        sample_rate=SAMPLE_RATE,
    )
    data = bytes(decoded.samples)
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(data)

    seconds = len(data) / 2 / SAMPLE_RATE
    print(f"{source.name} -> {target}  ({seconds:.2f} s, {len(data) // 2} samples)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
