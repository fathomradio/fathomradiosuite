#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Pack the published FreeDV weights into the file that FathomDigital reads.

  pack-freedv.py OUT DATA.c...

Each DATA.c is a generated weights file of the BSD-2-Clause RADE codec
(rade_dec_v2_data.c, rade_sync_data.c, rade_enc_v2_data.c) or of the
BSD-3-Clause Opus library (dnn/fargan_data.c, dnn/pitchdnn_data.c). NOTICE.txt beside the packed
files names the versions. Only numbers are read, and nothing of the C files is
run.

A layer keeps the 8-bit weights where there are some. Where the C file has the
weights before rounding as well, the two are compared.
"""

import re
import struct
import sys

ARRAY = re.compile(r"static const (\w+) (\w+)\[(\d+)\]\s*=\s*\{(.*?)\};", re.S)
LAYER = re.compile(r"linear_init\(&model->(\w+),\s*arrays,(.*?),\s*(\d+),\s*(\d+)\)", re.S)

SQUARE = re.compile(
    r'conv2d_init\(&model->(\w+),\s*arrays,\s*"(\w+)",\s*"(\w+)",\s*(\d+),\s*(\d+),\s*(\d+),\s*(\d+)\)'
)


def arrays(text):
    found = {}
    for kind, name, size, body in ARRAY.findall(text):
        parse = float if kind == "float" else int
        values = [parse(v) for v in body.replace("\n", "").split(",") if v.strip()]
        assert len(values) == int(size), name
        found[name] = values
    return found


def blocks(outputs, inputs, index):
    """The first output and input of every block of 8 by 4, in file order."""
    at = 0
    for row in range(0, outputs, 8):
        if index is None:
            columns = range(0, inputs, 4)
        else:
            columns = index[at + 1 : at + 1 + index[at]]
            at += 1 + index[at]
        for column in columns:
            yield row, column


def worst(outputs, inputs, index, small, scale, exact):
    """The largest difference between the weights before and after rounding,
    in steps of the rounding. This also proves that the layout is understood."""
    most = 0.0
    for n, (row, column) in enumerate(blocks(outputs, inputs, index)):
        for r in range(8):
            for c in range(4):
                rounded = small[32 * n + 4 * r + c]
                if index is None:
                    was = exact[(column + c) * outputs + row + r]
                else:
                    was = exact[32 * n + 8 * c + r]
                step = 127 * scale[row + r]
                most = max(most, abs(was / step - rounded))
    return most


def floats(values):
    return struct.pack(f"<{len(values)}f", *values)


def main(out, files):
    packed = []
    for file in files:
        text = open(file, encoding="utf-8").read()
        have = arrays(text)
        for name, names, inputs, outputs in LAYER.findall(text):
            inputs, outputs = int(inputs), int(outputs)
            part = lambda what: have.get(f"{name}_{what}") if f'"{name}_{what}"' in names else None
            bias, scale = part("bias"), part("scale")
            small, exact, index = part("weights_int8"), part("weights_float"), part("weights_idx")
            full = list(blocks(outputs, inputs, None))
            assert index is None or list(blocks(outputs, inputs, index)) == full, name
            entry = struct.pack("<B", len(name)) + name.encode()
            entry += struct.pack("<HHBB", inputs, outputs, small is not None, bias is not None)
            if bias is not None:
                assert len(bias) == outputs
                entry += floats(bias)
            if small is None:
                assert len(exact) == inputs * outputs, name
                entry += floats(exact)
            else:
                count = len(full)
                assert len(small) == 32 * count and len(scale) == outputs, name
                if exact is not None:
                    off = worst(outputs, inputs, index, small, scale, exact)
                    print(f"{name}: {inputs} to {outputs}, {count} blocks, rounded by {off:.2f} at most")
                    assert off < 0.51, name
                entry += floats(scale)
                entry += struct.pack(f"<{len(small)}b", *small)
            packed.append(entry)
        # A layer over a surface is the same small layer at every place. Its
        # inputs are the parts of each channel, by time and then by height.
        for name, bias, exact, *sizes in SQUARE.findall(text):
            channels, outputs, times, heights = map(int, sizes)
            inputs, exact = channels * times * heights, have[exact]
            assert len(exact) == inputs * outputs and len(have[bias]) == outputs, name
            entry = struct.pack("<B", len(name)) + name.encode()
            entry += struct.pack("<HHBB", inputs, outputs, False, True) + floats(have[bias])
            entry += floats([exact[o * inputs + i] for i in range(inputs) for o in range(outputs)])
            packed.append(entry)
    with open(out, "wb") as f:
        f.write(b"FVW1" + struct.pack("<H", len(packed)) + b"".join(packed))
    print(f"{out}: {len(packed)} layers")


main(sys.argv[1], sys.argv[2:])
