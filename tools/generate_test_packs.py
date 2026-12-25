#!/usr/bin/env python3
"""Generate a diverse suite of valid Minecraft resource pack ZIPs for testing PackOBF.

Produces deterministic, valid Minecraft resource packs spanning:
- All Minecraft versions supported by PackOBF (1.21.1 through 26.4.1) and multi-version ranges
- Wide variety of archive sizes (tiny ~1 KB to multi-megabyte HD packs)
- Legacy, modern, stacked, and cross-version overlays
- All PackOBF-handled asset types: blockstates (variants + multipart), models (parents,
  elements, rotations, overrides, TextureMaterial, light_emission, shade_direction_override),
  item definitions (model/tints, composite, condition, select, range_dispatch, special, empty),
  atlases (directory, single, unstitch, paletted_permutations, filter), fonts (bitmap, space,
  reference), sounds (mono/stereo/long Ogg Vorbis + events + vanilla overrides), languages,
  animated textures (.png.mcmeta), diverse PNG color types + ancillary chunks, version-accurate
  vanilla core shaders + custom #moj_import includes, resource filters, duplicate payloads,
  multi-namespace & dotted/nested paths, and >40-asset renamer wraparound tests.

Uses only Python standard library (no Pillow / ffmpeg required).
"""
from __future__ import annotations

import argparse
import datetime
import json
import math
import random
import struct
import zlib
import zipfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable

if __package__:
    from .mc_versions import FORMAT_TO_VERSION, VERSIONS, versions_in_range
    from .ogg_templates import make_ogg
else:
    from mc_versions import FORMAT_TO_VERSION, VERSIONS, versions_in_range
    from ogg_templates import make_ogg


# Vanilla blocks with no properties (variants: {"": ...} is always valid).
SIMPLE_VANILLA_BLOCKS = [
    "stone",
    "dirt",
    "cobblestone",
    "oak_planks",
    "spruce_planks",
    "birch_planks",
    "bricks",
    "glass",
    "diamond_block",
    "gold_block",
    "iron_block",
    "emerald_block",
    "lapis_block",
    "coal_block",
    "sandstone",
    "granite",
    "diorite",
    "andesite",
    "obsidian",
    "glowstone",
]

# Vanilla items that safely accept custom item definitions or overrides.
SIMPLE_VANILLA_ITEMS = [
    "stick",
    "apple",
    "paper",
    "diamond_sword",
    "iron_ingot",
    "gold_ingot",
    "emerald",
    "coal",
    "feather",
    "flint",
    "brick",
    "bowl",
    "book",
    "bone",
    "sugar",
    "clay_ball",
    "copper_ingot",
    "amethyst_shard",
    "blaze_rod",
    "nether_star",
]


# ---------------------------------------------------------------------------
# Pure-Python PNG encoder (supports RGBA, RGB, Gray, Gray+Alpha, Indexed+tRNS)
# ---------------------------------------------------------------------------

def _png_chunk(chunk_type: bytes, data: bytes) -> bytes:
    crc = zlib.crc32(chunk_type)
    crc = zlib.crc32(data, crc) & 0xFFFFFFFF
    return struct.pack(">I", len(data)) + chunk_type + data + struct.pack(">I", crc)


def make_png(
    width: int,
    height: int,
    seed: int = 0,
    *,
    color_type: int = 6,
    pattern: str = "checker",
    alpha_mode: str = "opaque",
    add_text_chunk: bool = False,
    compress_level: int = 1,
) -> bytes:
    """Create a valid PNG image with synthetic patterns.

    color_type:
      0 = Grayscale (8-bit)
      2 = RGB (8-bit)
      3 = Indexed palette (8-bit, 16-entry PLTE + optional tRNS)
      4 = Grayscale + Alpha (8-bit)
      6 = RGBA (8-bit)
    pattern: "checker", "gradient", "stripes", "solid", "noise", "border"
    alpha_mode: "opaque", "translucent", "transparent_border"
    """
    rng = random.Random(seed)
    c1 = (rng.randrange(256), rng.randrange(256), rng.randrange(256))
    c2 = (rng.randrange(256), rng.randrange(256), rng.randrange(256))
    c3 = (rng.randrange(256), rng.randrange(256), rng.randrange(256))

    extra_chunks: list[tuple[bytes, bytes]] = []
    if add_text_chunk:
        extra_chunks.append((b"tEXt", f"Comment\x00PackOBF test image seed={seed}".encode("latin1")))

    raw = bytearray()

    if color_type == 3:
        # 16-color deterministic palette
        palette = bytearray()
        for i in range(16):
            palette.extend((
                (c1[0] + i * 17) & 0xFF,
                (c2[1] + i * 29) & 0xFF,
                (c3[2] + i * 43) & 0xFF,
            ))
        extra_chunks.insert(0, (b"PLTE", bytes(palette)))
        if alpha_mode != "opaque":
            trns = bytes([0, 128] + [255] * 14)
            extra_chunks.insert(1, (b"tRNS", trns))

        tile = max(1, min(width, height) // 4)
        for y in range(height):
            raw.append(0)
            if pattern == "noise":
                row = rng.randbytes(width)
                raw.extend(b & 0x0F for b in row)
            else:
                yt = (y // tile) & 1
                row = bytearray(width)
                for x in range(width):
                    if pattern == "solid":
                        row[x] = (seed + 2) & 0x0F
                    elif pattern == "stripes":
                        row[x] = ((x + y) // max(1, tile)) & 0x0F
                    elif pattern == "gradient":
                        row[x] = ((x * 16) // max(1, width)) & 0x0F
                    else:
                        row[x] = 2 + (((x // tile) ^ yt) * 5) % 14
                    if alpha_mode == "transparent_border" and (x == 0 or y == 0 or x == width - 1 or y == height - 1):
                        row[x] = 0
                raw.extend(row)

    elif color_type == 0:
        # Grayscale
        for y in range(height):
            raw.append(0)
            if pattern == "noise":
                raw.extend(rng.randbytes(width))
            elif pattern == "solid":
                raw.extend(bytes([c1[0]]) * width)
            else:
                v = ((y * 255) // max(1, height - 1)) if height > 1 else c1[0]
                if pattern == "stripes":
                    raw.extend(bytes([((x * 13 + y * 7 + seed) & 0xFF) for x in range(width)]))
                else:
                    raw.extend(bytes([(v ^ ((x * 5) & 0xFF)) for x in range(width)]))

    elif color_type == 4:
        # Grayscale + Alpha
        a_val = 180 if alpha_mode == "translucent" else 255
        for y in range(height):
            raw.append(0)
            row = bytearray(width * 2)
            for x in range(width):
                g = (c1[0] + x * 9 + y * 11) & 0xFF
                a = 0 if (alpha_mode == "transparent_border" and (x == 0 or y == 0)) else a_val
                row[x * 2] = g
                row[x * 2 + 1] = a
            raw.extend(row)

    elif color_type == 2:
        # RGB (fast row-oriented path for large textures)
        if pattern == "noise":
            # Fast pseudo-random noisy rows using randbytes
            for _ in range(height):
                raw.append(0)
                raw.extend(rng.randbytes(width * 3))
        elif pattern == "solid":
            row_bytes = bytes(c1) * width
            for _ in range(height):
                raw.append(0)
                raw.extend(row_bytes)
        elif pattern == "checker":
            tile = max(1, min(width, height) // 4)
            p1, p2 = bytes(c1), bytes(c2)
            row_a = bytearray()
            row_b = bytearray()
            for x in range(width):
                if (x // tile) & 1:
                    row_a.extend(p2)
                    row_b.extend(p1)
                else:
                    row_a.extend(p1)
                    row_b.extend(p2)
            ra, rb = bytes(row_a), bytes(row_b)
            for y in range(height):
                raw.append(0)
                raw.extend(ra if ((y // tile) & 1) == 0 else rb)
        else:
            # gradient / stripes
            for y in range(height):
                raw.append(0)
                fy = y / max(1, height - 1)
                r0 = int(c1[0] * (1 - fy) + c2[0] * fy) & 0xFF
                g0 = int(c1[1] * (1 - fy) + c2[1] * fy) & 0xFF
                b0 = int(c1[2] * (1 - fy) + c2[2] * fy) & 0xFF
                if pattern == "stripes":
                    stripe_w = max(1, width // 8)
                    row = bytearray()
                    p_even = bytes((r0, g0, b0))
                    p_odd = bytes(((r0 ^ 0x55), (g0 ^ 0x33), (b0 ^ 0xAA)))
                    for x in range(width):
                        row.extend(p_even if (((x + y) // stripe_w) & 1) == 0 else p_odd)
                    raw.extend(row)
                else:
                    raw.extend(bytes((r0, g0, b0)) * width)

    else:
        # color_type == 6 (RGBA)
        a_fill = 160 if alpha_mode == "translucent" else 255
        if pattern == "noise":
            for y in range(height):
                raw.append(0)
                buf = bytearray(rng.randbytes(width * 4))
                if alpha_mode == "opaque":
                    buf[3::4] = b"\xff" * width
                elif alpha_mode == "translucent":
                    buf[3::4] = bytes([a_fill]) * width
                raw.extend(buf)
        elif pattern == "solid":
            px = bytes((c1[0], c1[1], c1[2], a_fill))
            row_bytes = px * width
            for y in range(height):
                raw.append(0)
                if alpha_mode == "transparent_border" and (y == 0 or y == height - 1):
                    raw.extend(b"\x00\x00\x00\x00" * width)
                elif alpha_mode == "transparent_border" and width >= 2:
                    raw.extend(b"\x00\x00\x00\x00" + px * (width - 2) + b"\x00\x00\x00\x00")
                else:
                    raw.extend(row_bytes)
        elif pattern == "checker":
            tile = max(1, min(width, height) // 4)
            p1 = bytes((c1[0], c1[1], c1[2], a_fill))
            p2 = bytes((c2[0], c2[1], c2[2], 255 if alpha_mode != "translucent" else 200))
            row_a = bytearray()
            row_b = bytearray()
            for x in range(width):
                if (x // tile) & 1:
                    row_a.extend(p2)
                    row_b.extend(p1)
                else:
                    row_a.extend(p1)
                    row_b.extend(p2)
            if alpha_mode == "transparent_border" and width >= 2:
                row_a[:4] = b"\x00\x00\x00\x00"
                row_a[-4:] = b"\x00\x00\x00\x00"
                row_b[:4] = b"\x00\x00\x00\x00"
                row_b[-4:] = b"\x00\x00\x00\x00"
            ra, rb = bytes(row_a), bytes(row_b)
            empty_row = b"\x00\x00\x00\x00" * width
            for y in range(height):
                raw.append(0)
                if alpha_mode == "transparent_border" and (y == 0 or y == height - 1):
                    raw.extend(empty_row)
                else:
                    raw.extend(ra if ((y // tile) & 1) == 0 else rb)
        else:
            # gradient / stripes / border
            for y in range(height):
                raw.append(0)
                fy = y / max(1, height - 1)
                r0 = int(c1[0] * (1 - fy) + c2[0] * fy) & 0xFF
                g0 = int(c1[1] * (1 - fy) + c2[1] * fy) & 0xFF
                b0 = int(c1[2] * (1 - fy) + c2[2] * fy) & 0xFF
                if pattern == "border":
                    if y == 0 or y == height - 1:
                        raw.extend(bytes((c3[0], c3[1], c3[2], 255)) * width)
                    elif width >= 2:
                        raw.extend(
                            bytes((c3[0], c3[1], c3[2], 255))
                            + bytes((r0, g0, b0, a_fill)) * (width - 2)
                            + bytes((c3[0], c3[1], c3[2], 255))
                        )
                    else:
                        raw.extend(bytes((r0, g0, b0, a_fill)))
                else:
                    stripe_w = max(1, width // 8)
                    row = bytearray()
                    p_even = bytes((r0, g0, b0, a_fill))
                    p_odd = bytes((c3[0], c3[1], c3[2], a_fill))
                    for x in range(width):
                        row.extend(p_even if (((x + y) // stripe_w) & 1) == 0 else p_odd)
                    raw.extend(row)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, color_type, 0, 0, 0)
    idat = zlib.compress(bytes(raw), level=compress_level)

    parts = [b"\x89PNG\r\n\x1a\n", _png_chunk(b"IHDR", ihdr)]
    for ctype, cdata in extra_chunks:
        parts.append(_png_chunk(ctype, cdata))
    parts.append(_png_chunk(b"IDAT", idat))
    parts.append(_png_chunk(b"IEND", b""))
    return b"".join(parts)


def make_palette_png(colors: list[tuple[int, int, int]]) -> bytes:
    """Create a 1-row RGB PNG containing the exact given palette colors."""
    width = len(colors)
    raw = bytearray([0])
    for r, g, b in colors:
        raw.extend((r, g, b))
    ihdr = struct.pack(">IIBBBBB", width, 1, 8, 2, 0, 0, 0)
    idat = zlib.compress(bytes(raw), level=6)
    return b"".join([
        b"\x89PNG\r\n\x1a\n",
        _png_chunk(b"IHDR", ihdr),
        _png_chunk(b"IDAT", idat),
        _png_chunk(b"IEND", b""),
    ])


def make_paletted_base_png(width: int, height: int, colors: list[tuple[int, int, int]], seed: int) -> bytes:
    """Create an RGBA PNG whose pixels strictly use the given palette colors (or transparent)."""
    n = len(colors)
    tile = max(1, min(width, height) // 4)
    raw = bytearray()
    for y in range(height):
        raw.append(0)
        for x in range(width):
            if x == 0 or y == 0:
                raw.extend((0, 0, 0, 0))
            else:
                r, g, b = colors[((x // tile) + (y // tile) + seed) % n]
                raw.extend((r, g, b, 255))
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    idat = zlib.compress(bytes(raw), level=6)
    return b"".join([
        b"\x89PNG\r\n\x1a\n",
        _png_chunk(b"IHDR", ihdr),
        _png_chunk(b"IDAT", idat),
        _png_chunk(b"IEND", b""),
    ])


def make_animated_strip_png(frame_size: int, frames: int, seed: int, pattern: str = "checker") -> bytes:
    """Create a valid vertical animation strip PNG (frame_size x frame_size*frames)."""
    width = frame_size
    height = frame_size * frames
    return make_png(width, height, seed=seed, color_type=6, pattern=pattern, alpha_mode="opaque")


# ---------------------------------------------------------------------------
# Version-aware JSON & shader helpers
# ---------------------------------------------------------------------------

def max_format_value(major: int, array_style: bool) -> int | list[int]:
    if not array_style:
        return major
    version = FORMAT_TO_VERSION.get(major)
    return [major, version.minor if version else 0]


def build_pack_mcmeta(
    description: str,
    min_fmt: int,
    max_fmt: int,
    *,
    overlays: list[dict[str, Any]] | None = None,
    supported_formats_style: str = "list",
    modern_array_style: bool = True,
    filter_blocks: list[dict[str, str]] | None = None,
    extra: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Build a valid pack.mcmeta for legacy (<=64), modern (>=65), or cross-boundary packs."""
    pack_obj: dict[str, Any] = {"description": description}

    if max_fmt <= 64:
        # Pre-1.21.9 format rules
        pack_obj["pack_format"] = min_fmt
        if min_fmt != max_fmt:
            if supported_formats_style == "object":
                pack_obj["supported_formats"] = {
                    "min_inclusive": min_fmt,
                    "max_inclusive": max_fmt,
                }
            else:
                pack_obj["supported_formats"] = [min_fmt, max_fmt]
    elif min_fmt >= 65:
        # 1.21.9+ format rules: min_format & max_format only (no supported_formats!)
        pack_obj["min_format"] = [min_fmt, 0] if modern_array_style else min_fmt
        pack_obj["max_format"] = max_format_value(max_fmt, modern_array_style)
    else:
        # Cross-boundary (min <= 64 and max >= 65): declare both legacy and modern bounds
        pack_obj["pack_format"] = min_fmt
        if supported_formats_style == "object":
            pack_obj["supported_formats"] = {
                "min_inclusive": min_fmt,
                "max_inclusive": max_fmt,
            }
        else:
            pack_obj["supported_formats"] = [min_fmt, max_fmt]
        pack_obj["min_format"] = [min_fmt, 0] if modern_array_style else min_fmt
        pack_obj["max_format"] = max_format_value(max_fmt, modern_array_style)

    mcmeta: dict[str, Any] = {"pack": pack_obj}
    if overlays:
        mcmeta["overlays"] = {"entries": overlays}
    if filter_blocks:
        mcmeta["filter"] = {"block": filter_blocks}
    if extra:
        mcmeta.update(extra)
    return mcmeta


def build_overlay_entry(
    directory: str,
    ov_min: int,
    ov_max: int,
    pack_min: int,
    pack_max: int,
    *,
    legacy_style: str = "list",
    modern_array_style: bool = True,
) -> dict[str, Any]:
    """Build a valid overlay entry matching the pack's format era."""
    # Vanilla rejects path separators here, even for ZIP packs.
    if "/" in directory or "\\" in directory:
        raise ValueError(f"Overlay directory must be a single name: {directory}")
    entry: dict[str, Any] = {"directory": directory}
    if pack_max <= 64:
        if legacy_style == "int" and ov_min == ov_max:
            entry["formats"] = ov_min
        elif legacy_style == "object":
            entry["formats"] = {"min_inclusive": ov_min, "max_inclusive": ov_max}
        else:
            entry["formats"] = [ov_min, ov_max]
    elif pack_min >= 65:
        entry["min_format"] = [ov_min, 0] if modern_array_style else ov_min
        entry["max_format"] = max_format_value(ov_max, modern_array_style)
    else:
        # Cross-boundary pack: overlays with ov_min <= 64 include both formats and min/max_format.
        if ov_min <= 64:
            entry["formats"] = [ov_min, ov_max]
        entry["min_format"] = [ov_min, 0] if modern_array_style else ov_min
        entry["max_format"] = max_format_value(ov_max, modern_array_style)
    return entry


def make_shader_include(ns: str = "custom", func_name: str = "applyColorHelper", scale: float = 1.0) -> str:
    """Valid Minecraft GLSL include file with local variables and comments for shader compression."""
    return f"""// PackOBF synthetic shader include ({ns})
vec4 {func_name}(vec4 inputColor) {{
    float scaleFactor = {scale:.4f};
    float alphaValue = inputColor.a;
    vec3 clampedRgb = clamp(inputColor.rgb * scaleFactor, 0.0, 1.0);
    return vec4(clampedRgb, alphaValue);
}}
"""


def make_gui_fsh(
    pack_format: int,
    *,
    include_id: str | None = "custom:color_math.glsl",
    func_name: str = "applyColorHelper",
) -> tuple[str, str]:
    """Return (relative shader path under assets/, GLSL source) valid for `pack_format`."""
    # 1.21.1 uses rendertype_gui.fsh; 1.21.2+ uses gui.fsh.
    shader_path = (
        "assets/minecraft/shaders/core/rendertype_gui.fsh"
        if pack_format <= 34
        else "assets/minecraft/shaders/core/gui.fsh"
    )
    glsl_ver = 330 if pack_format >= 69 else 150
    uses_ubo = pack_format >= 63

    uses_spirv = pack_format >= 97
    directive = "#include" if uses_spirv else "#moj_import"
    location = "layout(location = 0) " if uses_spirv else ""
    lines = [f"#version {glsl_ver}", "// PackOBF test shader"]
    if uses_spirv:
        lines.append("#extension GL_ARB_separate_shader_objects : require")
    if uses_ubo:
        lines.append(f"{directive} <minecraft:dynamictransforms.glsl>")
    if include_id:
        if pack_format == 34:
            include_id = include_id.split(":", 1)[-1]
        lines.append(f"{directive} <{include_id}>")
    lines.append("")
    if not uses_ubo:
        lines.append("uniform vec4 ColorModulator;")
        lines.append("")
    lines.extend([
        f"{location}in vec4 vertexColor;",
        f"{location}out vec4 fragColor;",
        "",
        "float computeAlphaGuard(float alphaInput) {",
        "    float threshold = 0.0;",
        "    return alphaInput - threshold;",
        "}",
        "",
        "void main() {",
        f"    vec4 tintedColor = {func_name}(vertexColor);" if include_id else "    vec4 tintedColor = vertexColor;",
        "    if (computeAlphaGuard(tintedColor.a) <= 0.0) {",
        "        discard;",
        "    }",
        "    fragColor = tintedColor * ColorModulator;",
        "}",
        "",
    ])
    return shader_path, "\n".join(lines)


# ---------------------------------------------------------------------------
# Pack builder helper
# ---------------------------------------------------------------------------

@dataclass
class PackBuilder:
    name: str
    size_tier: str
    description: str
    min_format: int
    max_format: int
    features: set[str] = field(default_factory=set)
    files: dict[str, bytes] = field(default_factory=dict)
    directories: list[str] = field(default_factory=list)
    pretty_json: bool = True

    @property
    def mc_versions(self) -> list[str]:
        return versions_in_range(self.min_format, self.max_format)

    def add_bytes(self, path: str, data: bytes) -> None:
        self.files[path] = data

    def add_text(self, path: str, text: str) -> None:
        self.files[path] = text.encode("utf-8")

    def add_json(self, path: str, obj: Any, *, indent: int | None = None) -> None:
        if indent is None:
            indent = 2 if self.pretty_json else None
        text = json.dumps(obj, indent=indent, ensure_ascii=False)
        self.files[path] = text.encode("utf-8")

    def add_dir(self, path: str) -> None:
        if not path.endswith("/"):
            path += "/"
        if path not in self.directories:
            self.directories.append(path)

    def add_block_cube(
        self,
        ns: str,
        name: str,
        tex_size: int = 16,
        seed: int = 0,
        *,
        overlay: str = "",
        color_type: int = 6,
        pattern: str = "checker",
        alpha_mode: str = "opaque",
        animated_frames: int = 0,
        use_texture_material: bool = False,
        add_text_chunk: bool = False,
    ) -> str:
        """Add a cube_all block model + texture (+ optional animation .mcmeta). Returns model ID."""
        prefix = f"{overlay}/" if overlay else ""
        tex_id = f"{ns}:block/{name}"
        model_id = f"{ns}:block/{name}"

        if animated_frames > 1:
            png = make_animated_strip_png(tex_size, animated_frames, seed=seed, pattern=pattern)
            self.add_bytes(f"{prefix}assets/{ns}/textures/block/{name}.png", png)
            self.add_json(
                f"{prefix}assets/{ns}/textures/block/{name}.png.mcmeta",
                {
                    "animation": {
                        "frametime": 4,
                        "interpolate": True,
                        "frames": [*range(animated_frames - 1), {"index": animated_frames - 1, "time": 6}],
                    }
                },
            )
            self.features.add("animated_textures")
        else:
            png = make_png(
                tex_size,
                tex_size,
                seed=seed,
                color_type=color_type,
                pattern=pattern,
                alpha_mode=alpha_mode,
                add_text_chunk=add_text_chunk,
            )
            self.add_bytes(f"{prefix}assets/{ns}/textures/block/{name}.png", png)

        tex_ref: Any = (
            {"sprite": tex_id, "force_translucent": True}
            if use_texture_material
            else tex_id
        )
        self.add_json(
            f"{prefix}assets/{ns}/models/block/{name}.json",
            {
                "parent": "minecraft:block/cube_all",
                "textures": {"all": tex_ref},
            },
        )
        self.features.update(["models", "textures"])
        return model_id

    def add_item_generated(
        self,
        ns: str,
        name: str,
        tex_size: int = 16,
        seed: int = 0,
        *,
        overlay: str = "",
        color_type: int = 6,
        pattern: str = "border",
        alpha_mode: str = "transparent_border",
        add_display_on_shelf: bool = False,
    ) -> str:
        """Add a generated item model + item texture. Returns model ID."""
        prefix = f"{overlay}/" if overlay else ""
        tex_id = f"{ns}:item/{name}"
        model_id = f"{ns}:item/{name}"

        png = make_png(
            tex_size,
            tex_size,
            seed=seed,
            color_type=color_type,
            pattern=pattern,
            alpha_mode=alpha_mode,
        )
        self.add_bytes(f"{prefix}assets/{ns}/textures/item/{name}.png", png)

        model_json: dict[str, Any] = {
            "parent": "minecraft:item/generated",
            "textures": {"layer0": tex_id},
        }
        if add_display_on_shelf:
            model_json["display"] = {
                "gui": {"rotation": [0, 0, 0], "translation": [0, 0, 0], "scale": [1, 1, 1]},
                "on_shelf": {"rotation": [0, 180, 0], "translation": [0, 0, 0], "scale": [0.9, 0.9, 0.9]},
            }
        self.add_json(f"{prefix}assets/{ns}/models/item/{name}.json", model_json)
        self.features.update(["models", "textures"])
        return model_id

    def bind_block_models(
        self,
        vanilla_block: str,
        model_ids: list[str],
        *,
        overlay: str = "",
        allow_z_rotation: bool = False,
    ) -> None:
        """Bind one or more models to a property-less vanilla blockstate so MC loads them all."""
        prefix = f"{overlay}/" if overlay else ""
        if len(model_ids) == 1:
            variant: Any = {"model": model_ids[0]}
            if allow_z_rotation:
                variant["z"] = 90
        else:
            variants_list = []
            for idx, mid in enumerate(model_ids):
                entry: dict[str, Any] = {"model": mid, "weight": 1 + (idx % 4)}
                if idx % 3 == 1:
                    entry["y"] = 90
                    entry["uvlock"] = True
                if allow_z_rotation and idx % 4 == 2:
                    entry["z"] = 180
                variants_list.append(entry)
            variant = variants_list
        self.add_json(
            f"{prefix}assets/minecraft/blockstates/{vanilla_block}.json",
            {"variants": {"": variant}},
        )
        self.features.add("blockstates")

    def bind_item_models(
        self,
        vanilla_item: str,
        model_ids: list[str],
        *,
        overlay: str = "",
        legacy_overrides: bool = False,
        oversized_in_gui: bool = False,
        swap_animation_scale: float | None = None,
    ) -> None:
        """Bind one or more item models to a vanilla item (via items/ on 1.21.4+ or overrides on <=1.21.3)."""
        prefix = f"{overlay}/" if overlay else ""
        if legacy_overrides:
            # 1.21.1 - 1.21.3: override vanilla item model with custom_model_data predicates.
            overrides = [
                {"predicate": {"custom_model_data": idx + 1}, "model": mid}
                for idx, mid in enumerate(model_ids[1:])
            ]
            model_doc: dict[str, Any] = {
                "parent": model_ids[0],
            }
            if overrides:
                model_doc["overrides"] = overrides
            self.add_json(f"{prefix}assets/minecraft/models/item/{vanilla_item}.json", model_doc)
            self.features.add("legacy_item_overrides")
            return

        if len(model_ids) == 1:
            root_model: dict[str, Any] = {"type": "minecraft:model", "model": model_ids[0]}
        else:
            root_model = {
                "type": "minecraft:range_dispatch",
                "property": "minecraft:custom_model_data",
                "entries": [
                    {
                        "threshold": float(idx + 1),
                        "model": {"type": "minecraft:model", "model": mid},
                    }
                    for idx, mid in enumerate(model_ids[1:])
                ],
                "fallback": {"type": "minecraft:model", "model": model_ids[0]},
            }

        item_doc: dict[str, Any] = {"model": root_model}
        if oversized_in_gui:
            item_doc["oversized_in_gui"] = True
        if swap_animation_scale is not None:
            item_doc["swap_animation_scale"] = swap_animation_scale
        self.add_json(f"{prefix}assets/minecraft/items/{vanilla_item}.json", item_doc)
        self.features.add("items")

    def add_font_suite(self, ns: str, seed: int, *, overlay: str = "") -> None:
        """Add valid bitmap + space + reference fonts."""
        prefix = f"{overlay}/" if overlay else ""
        # 32x32 PNG with 4x4 grid (8x8 pixels per glyph) -> 4 rows x 4 PUA chars
        font_png = make_png(32, 32, seed=seed, color_type=6, pattern="checker", alpha_mode="opaque")
        self.add_bytes(f"{prefix}assets/{ns}/textures/font/glyphs.png", font_png)
        chars = [
            "\uE000\uE001\uE002\uE003",
            "\uE004\uE005\uE006\uE007",
            "\uE008\uE009\uE00A\uE00B",
            "\uE00C\uE00D\uE00E\uE00F",
        ]
        self.add_json(
            f"{prefix}assets/{ns}/font/icons.json",
            {
                "providers": [
                    {
                        "type": "bitmap",
                        "file": f"{ns}:font/glyphs.png",
                        "height": 8,
                        "ascent": 7,
                        "chars": chars,
                    },
                    {
                        "type": "space",
                        "advances": {"\uE0F0": 4.0, "\uE0F1": -2.0},
                    },
                ]
            },
        )
        self.add_json(
            f"{prefix}assets/{ns}/font/hud.json",
            {
                "providers": [
                    {"type": "reference", "id": f"{ns}:icons"},
                    {"type": "reference", "id": "minecraft:include/space"},
                ]
            },
        )
        self.features.add("fonts")

    def add_sound_suite(
        self,
        ns: str,
        count: int,
        seed: int,
        *,
        overlay: str = "",
        include_medium: bool = True,
        include_duplicates: bool = False,
        include_vanilla_override: bool = False,
    ) -> None:
        """Add valid Ogg Vorbis sounds and sounds.json registrations."""
        prefix = f"{overlay}/" if overlay else ""
        sounds_json: dict[str, Any] = {}
        kinds = ["mono_short", "stereo_short"] + (["mono_medium"] if include_medium else [])

        for i in range(count):
            kind = kinds[i % len(kinds)]
            serial = 1 if (include_duplicates and i % 4 == 3) else (seed * 1000 + i + 2)
            ogg = make_ogg(kind, serial=serial)
            rel_sound = f"sfx/tone_{i:03d}"
            self.add_bytes(f"{prefix}assets/{ns}/sounds/{rel_sound}.ogg", ogg)

            event_key = f"sfx.tone_{i:03d}"
            if i % 3 == 0:
                sounds_json[event_key] = {
                    "subtitle": f"subtitles.{ns}.tone_{i:03d}",
                    "sounds": [f"{ns}:{rel_sound}"],
                }
            elif i % 3 == 1:
                sounds_json[event_key] = {
                    "subtitle": f"subtitles.{ns}.tone_{i:03d}",
                    "sounds": [
                        {
                            "name": f"{ns}:{rel_sound}",
                            "volume": 0.85,
                            "pitch": 1.1,
                            "weight": 2,
                            "stream": kind == "mono_medium",
                            "preload": False,
                            "attenuation_distance": 16,
                        }
                    ],
                }
            else:
                # Reference both the file and an earlier event to test sound event redirection
                prev_event = f"{ns}:sfx.tone_{max(0, i - 1):03d}"
                sounds_json[event_key] = {
                    "sounds": [
                        f"{ns}:{rel_sound}",
                        {"type": "event", "name": prev_event, "volume": 0.6, "pitch": 0.9},
                    ]
                }

        self.add_json(f"{prefix}assets/{ns}/sounds.json", sounds_json)

        if include_vanilla_override:
            v_ogg = make_ogg("mono_short", serial=seed * 1000 + 999)
            self.add_bytes(f"{prefix}assets/minecraft/sounds/custom_fx/ping.ogg", v_ogg)
            self.add_json(
                f"{prefix}assets/minecraft/sounds.json",
                {
                    "packobf.ping": {
                        "replace": False,
                        "sounds": ["minecraft:custom_fx/ping"],
                    }
                },
            )
        self.features.add("sounds")

    def add_lang_files(self, ns: str, keys: dict[str, str], *, overlay: str = "", locales: tuple[str, ...] = ("en_us",)) -> None:
        prefix = f"{overlay}/" if overlay else ""
        for locale in locales:
            localized = {k: f"[{locale}] {v}" if locale != "en_us" else v for k, v in keys.items()}
            self.add_json(f"{prefix}assets/{ns}/lang/{locale}.json", localized)
        self.features.add("lang")

    def add_pack_png(self, seed: int, size: int = 32) -> None:
        self.add_bytes("pack.png", make_png(size, size, seed=seed, color_type=6, pattern="border"))
        self.features.add("pack_png")

    def write_zip(self, dest_path: Path) -> tuple[int, int]:
        """Write deterministic ZIP archive and return (size_bytes, file_count)."""
        dest_path.parent.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(dest_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
            for d in sorted(self.directories):
                info = zipfile.ZipInfo(d, date_time=(2026, 1, 1, 0, 0, 0))
                zf.writestr(info, b"")
            for path in sorted(self.files.keys()):
                info = zipfile.ZipInfo(path, date_time=(2026, 1, 1, 0, 0, 0))
                info.compress_type = zipfile.ZIP_DEFLATED
                zf.writestr(info, self.files[path])
        return dest_path.stat().st_size, len(self.files)


# ---------------------------------------------------------------------------
# Named resource pack recipes (22 distinct profiles covering all axes)
# ---------------------------------------------------------------------------

def _recipe_01_tiny_minimal_26_2(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="01_tiny_minimal_26_2",
        size_tier="tiny",
        description="Minimal valid 26.2 pack (1 blockstate, 1 model, 1 8x8 PNG)",
        min_format=88,
        max_format=88,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("Minimal 26.2 test pack", 88, 88))
    mid = p.add_block_cube("tiny", "tile", tex_size=8, seed=seed + 1)
    p.bind_block_models("stone", [mid])
    return p


def _recipe_02_tiny_minimal_1_21_4(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="02_tiny_minimal_1_21_4",
        size_tier="tiny",
        description="Minimal valid 1.21.4 pack with 1 item definition",
        min_format=46,
        max_format=46,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("Minimal 1.21.4 test pack", 46, 46))
    mid = p.add_item_generated("tiny", "wand", tex_size=16, seed=seed + 2)
    p.bind_item_models("stick", [mid])
    return p


def _recipe_03_legacy_1_21_1_overrides(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="03_legacy_1_21_1_overrides",
        size_tier="small",
        description="1.21.1 legacy pack with item overrides, rendertype_gui.fsh shader, sounds, lang",
        min_format=34,
        max_format=34,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("Legacy 1.21.1 overrides pack", 34, 34))
    p.add_pack_png(seed + 3)
    p.add_dir("assets/")
    p.add_dir("assets/legacy/")

    item_models = [
        p.add_item_generated("legacy", f"blade_{i}", tex_size=16, seed=seed + 10 + i)
        for i in range(6)
    ]
    p.bind_item_models("diamond_sword", item_models, legacy_overrides=True)

    # Extra predicates override (damage/damaged)
    bow_models = [
        p.add_item_generated("legacy", f"relic_{i}", tex_size=16, seed=seed + 20 + i)
        for i in range(3)
    ]
    p.add_json(
        "assets/minecraft/models/item/stick.json",
        {
            "parent": bow_models[0],
            "overrides": [
                {"predicate": {"custom_model_data": 10}, "model": bow_models[1]},
                {"predicate": {"damaged": 1, "damage": 0.5}, "model": bow_models[2]},
            ],
        },
    )

    block_models = [
        p.add_block_cube("legacy", f"stone_{i}", tex_size=16, seed=seed + 30 + i)
        for i in range(4)
    ]
    p.bind_block_models("stone", block_models)

    # 1.21.1 shader (rendertype_gui.fsh + custom include)
    p.add_text("assets/minecraft/shaders/include/color_math.glsl", make_shader_include("minecraft"))
    sh_path, sh_src = make_gui_fsh(34)
    p.add_text(sh_path, sh_src)
    p.features.add("shaders")

    p.add_sound_suite("legacy", count=4, seed=seed + 3, include_medium=False)
    p.add_lang_files("legacy", {"item.legacy.blade": "Legacy Blade", "subtitles.legacy.tone_000": "Legacy Tone"})
    return p


def _recipe_04_legacy_1_21_3_light_emission(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="04_legacy_1_21_3_light_emission",
        size_tier="small",
        description="1.21.3 (v1-21-2) pack with light_emission model elements, gui.fsh, animated textures",
        min_format=42,
        max_format=42,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("1.21.3 light_emission pack", 42, 42))
    p.add_pack_png(seed + 4)

    tex_glow = make_animated_strip_png(16, 4, seed=seed + 40)
    p.add_bytes("assets/glow/textures/block/lamp.png", tex_glow)
    p.add_json("assets/glow/textures/block/lamp.png.mcmeta", {"animation": {"frametime": 3, "interpolate": True}})
    p.features.add("animated_textures")

    p.add_json(
        "assets/glow/models/block/lamp.json",
        {
            "parent": "minecraft:block/block",
            "ambientocclusion": False,
            "textures": {"all": "glow:block/lamp", "particle": "glow:block/lamp"},
            "elements": [
                {
                    "from": [2, 2, 2],
                    "to": [14, 14, 14],
                    "light_emission": 12,
                    "shade": False,
                    "rotation": {"origin": [8, 8, 8], "axis": "y", "angle": 22.5, "rescale": True},
                    "faces": {
                        d: {"texture": "#all", "uv": [0, 0, 16, 16], "rotation": 90}
                        for d in ("north", "south", "east", "west", "up", "down")
                    },
                }
            ],
        },
    )
    p.bind_block_models("glowstone", ["glow:block/lamp"])

    item_models = [p.add_item_generated("glow", f"orb_{i}", seed=seed + 45 + i) for i in range(3)]
    p.bind_item_models("apple", item_models, legacy_overrides=True)

    p.add_text("assets/custom/shaders/include/color_math.glsl", make_shader_include("custom"))
    sh_path, sh_src = make_gui_fsh(42)
    p.add_text(sh_path, sh_src)
    p.features.add("shaders")
    return p


def _recipe_05_items_kitchen_sink_1_21_4(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="05_items_kitchen_sink_1_21_4",
        size_tier="small",
        description="1.21.4 pack exercising all item definition types (model/tints, composite, condition, select, range_dispatch, special, empty)",
        min_format=46,
        max_format=46,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("1.21.4 item definitions kitchen sink", 46, 46))
    p.add_pack_png(seed + 5)

    m = [p.add_item_generated("arsenal", f"piece_{i}", tex_size=16, seed=seed + 50 + i) for i in range(14)]

    # 1. model + tints
    p.add_json(
        "assets/minecraft/items/stick.json",
        {
            "hand_animation_on_swap": False,
            "model": {
                "type": "minecraft:model",
                "model": m[0],
                "tints": [
                    {"type": "minecraft:constant", "value": 16733525},
                    {"type": "minecraft:dye", "default": -6265536},
                    {"type": "minecraft:custom_model_data", "index": 0, "default": 65280},
                ],
            },
        },
    )

    # 2. composite + empty
    p.add_json(
        "assets/minecraft/items/apple.json",
        {
            "model": {
                "type": "minecraft:composite",
                "models": [
                    {"type": "minecraft:model", "model": m[1]},
                    {"type": "minecraft:model", "model": m[2]},
                    {"type": "minecraft:empty"},
                ],
            }
        },
    )

    # 3. nested conditions (damaged, selected, using_item, custom_model_data, has_component)
    p.add_json(
        "assets/minecraft/items/diamond_sword.json",
        {
            "model": {
                "type": "minecraft:condition",
                "property": "minecraft:damaged",
                "on_true": {
                    "type": "minecraft:condition",
                    "property": "minecraft:selected",
                    "on_true": {"type": "minecraft:model", "model": m[3]},
                    "on_false": {"type": "minecraft:model", "model": m[4]},
                },
                "on_false": {
                    "type": "minecraft:condition",
                    "property": "minecraft:has_component",
                    "component": "minecraft:enchantments",
                    "on_true": {"type": "minecraft:model", "model": m[5]},
                    "on_false": {
                        "type": "minecraft:condition",
                        "property": "minecraft:custom_model_data",
                        "index": 0,
                        "on_true": {"type": "minecraft:model", "model": m[6]},
                        "on_false": {"type": "minecraft:model", "model": m[7]},
                    },
                },
            }
        },
    )

    # 4. select (display_context with list + single when, main_hand, custom_model_data)
    p.add_json(
        "assets/minecraft/items/paper.json",
        {
            "model": {
                "type": "minecraft:select",
                "property": "minecraft:display_context",
                "cases": [
                    {"when": "gui", "model": {"type": "minecraft:model", "model": m[8]}},
                    {
                        "when": ["firstperson_righthand", "firstperson_lefthand"],
                        "model": {
                            "type": "minecraft:select",
                            "property": "minecraft:main_hand",
                            "cases": [
                                {"when": "left", "model": {"type": "minecraft:model", "model": m[9]}},
                                {"when": "right", "model": {"type": "minecraft:model", "model": m[10]}},
                            ],
                            "fallback": {"type": "minecraft:model", "model": m[8]},
                        },
                    },
                ],
                "fallback": {
                    "type": "minecraft:select",
                    "property": "minecraft:custom_model_data",
                    "index": 0,
                    "cases": [
                        {"when": "gold", "model": {"type": "minecraft:model", "model": m[11]}},
                        {"when": ["silver", "bronze"], "model": {"type": "minecraft:model", "model": m[12]}},
                    ],
                    "fallback": {"type": "minecraft:model", "model": m[13]},
                },
            }
        },
    )

    # 5. range_dispatch + special
    p.add_json(
        "assets/minecraft/items/flint.json",
        {
            "model": {
                "type": "minecraft:range_dispatch",
                "property": "minecraft:count",
                "normalize": False,
                "scale": 1.0,
                "entries": [
                    {"threshold": 1.0, "model": {"type": "minecraft:model", "model": m[0]}},
                    {"threshold": 16.0, "model": {"type": "minecraft:special", "model": {"type": "minecraft:trident"}, "base": m[1]}},
                    {"threshold": 32.0, "model": {"type": "minecraft:special", "model": {"type": "minecraft:shield"}, "base": m[2]}},
                ],
                "fallback": {"type": "minecraft:model", "model": m[3]},
            }
        },
    )
    p.features.add("items")
    return p


def _recipe_06_blockstates_multipart_1_21_5(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="06_blockstates_multipart_1_21_5",
        size_tier="small",
        description="1.21.5 pack with multipart blockstates (OR/AND), weighted variants, model parent chains",
        min_format=55,
        max_format=55,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("1.21.5 blockstates and parent chains", 55, 55))

    # Custom parent model chain: grand_parent -> mid_parent -> leaf
    p.add_json(
        "assets/arch/models/block/base_pillar.json",
        {
            "parent": "minecraft:block/block",
            "gui_light": "side",
            "elements": [
                {
                    "from": [4, 0, 4],
                    "to": [12, 16, 12],
                    "faces": {
                        "north": {"texture": "#side", "cullface": "north"},
                        "south": {"texture": "#side"},
                        "east": {"texture": "#side"},
                        "west": {"texture": "#side"},
                        "up": {"texture": "#end", "cullface": "up"},
                        "down": {"texture": "#end", "cullface": "down"},
                    },
                }
            ],
        },
    )
    p.add_bytes("assets/arch/textures/block/post_side.png", make_png(16, 16, seed=seed + 60))
    p.add_bytes("assets/arch/textures/block/post_end.png", make_png(16, 16, seed=seed + 61))
    p.add_json(
        "assets/arch/models/block/fence_post.json",
        {
            "parent": "arch:block/base_pillar",
            "textures": {
                "side": "arch:block/post_side",
                "end": "arch:block/post_end",
                "particle": "arch:block/post_side",
            },
        },
    )
    arm = p.add_block_cube("arch", "fence_arm", seed=seed + 62)

    # Multipart on oak_fence (valid properties: north, south, east, west, waterlogged)
    p.add_json(
        "assets/minecraft/blockstates/oak_fence.json",
        {
            "multipart": [
                {"apply": {"model": "arch:block/fence_post"}},
                {"when": {"north": "true"}, "apply": {"model": arm, "uvlock": True}},
                {"when": {"OR": [{"east": "true"}, {"west": "true"}]}, "apply": {"model": arm, "y": 90, "uvlock": True}},
                {"when": {"AND": [{"south": "true"}, {"waterlogged": "false"}]}, "apply": [{"model": arm, "y": 180, "weight": 2}, {"model": arm, "y": 270, "weight": 1}]},
            ]
        },
    )

    # Stateful variants on redstone_lamp (lit=false / lit=true)
    lamp_off = p.add_block_cube("arch", "lamp_off", seed=seed + 63)
    lamp_on = p.add_block_cube("arch", "lamp_on", seed=seed + 64, animated_frames=4)
    p.add_json(
        "assets/minecraft/blockstates/redstone_lamp.json",
        {
            "variants": {
                "lit=false": {"model": lamp_off},
                "lit=true": [
                    {"model": lamp_on, "x": 0, "y": 0, "weight": 3},
                    {"model": lamp_on, "x": 90, "y": 180, "uvlock": True, "weight": 1},
                ],
            }
        },
    )
    p.features.update(["blockstates", "multipart", "model_parent_chains"])
    return p


def _recipe_07_shaders_and_filter_1_21_6(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="07_shaders_and_filter_1_21_6",
        size_tier="small",
        description="1.21.6 pack with UBO shaders (gui.fsh + position_color.fsh), custom includes, resource filter, oversized_in_gui",
        min_format=63,
        max_format=63,
    )
    p.add_json(
        "pack.mcmeta",
        build_pack_mcmeta(
            "1.21.6 shaders + filter pack",
            63,
            63,
            filter_blocks=[{"namespace": "unused_filter_ns", "path": "textures/never/.*"}],
        ),
    )
    p.add_pack_png(seed + 7)

    p.add_text("assets/custom/shaders/include/color_math.glsl", make_shader_include("custom", "applyColorHelper", 0.98))
    p.add_text("assets/custom/shaders/include/extra_math.glsl", make_shader_include("custom", "applyExtraBoost", 1.0))

    sh_path, sh_src = make_gui_fsh(63, include_id="custom:color_math.glsl", func_name="applyColorHelper")
    p.add_text(sh_path, sh_src)
    # Also override position_color.fsh (same UBO interface in 1.21.6)
    _, pc_src = make_gui_fsh(63, include_id="custom:extra_math.glsl", func_name="applyExtraBoost")
    p.add_text("assets/minecraft/shaders/core/position_color.fsh", pc_src)
    p.features.update(["shaders", "resource_filter"])

    mid = p.add_item_generated("shpack", "crystal", seed=seed + 70)
    p.bind_item_models("emerald", [mid], oversized_in_gui=True)
    return p


def _recipe_08_atlases_all_sources_1_21_8(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="08_atlases_all_sources_1_21_8",
        size_tier="medium",
        description="1.21.8 pack exercising all 5 atlas source types (directory, single, unstitch, paletted_permutations, filter) in the combined blocks and items atlas",
        min_format=64,
        max_format=64,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("1.21.8 all atlas sources", 64, 64))
    p.add_pack_png(seed + 8)

    # 1. directory sources for both block and item sprites
    p.add_bytes("assets/atlasdemo/textures/custom_blocks/tile_a.png", make_png(16, 16, seed=seed + 80))
    p.add_bytes("assets/atlasdemo/textures/custom_blocks/tile_b.png", make_png(16, 16, seed=seed + 81))
    p.add_bytes("assets/atlasdemo/textures/custom_items/badge.png", make_png(16, 16, seed=seed + 82))

    # 2. single source (with explicit sprite alias AND without sprite alias)
    p.add_bytes("assets/atlasdemo/textures/raw/gem_source.png", make_png(16, 16, seed=seed + 83))
    p.add_bytes("assets/atlasdemo/textures/raw/direct_icon.png", make_png(16, 16, seed=seed + 84))

    # 3. unstitch source (32x32 sprite sheet split into 4 regions)
    p.add_bytes("assets/atlasdemo/textures/sheets/quad_sheet.png", make_png(32, 32, seed=seed + 85, pattern="stripes"))

    # 4. paletted_permutations source (matching 4-color palette key + 2 permutations + base texture)
    key_colors = [(20, 20, 20), (90, 90, 90), (170, 170, 170), (240, 240, 240)]
    gold_colors = [(80, 50, 10), (160, 110, 20), (220, 175, 40), (255, 235, 110)]
    aqua_colors = [(10, 60, 80), (20, 120, 160), (60, 190, 220), (160, 245, 255)]
    p.add_bytes("assets/atlasdemo/textures/palettes/key.png", make_palette_png(key_colors))
    p.add_bytes("assets/atlasdemo/textures/palettes/gold.png", make_palette_png(gold_colors))
    p.add_bytes("assets/atlasdemo/textures/palettes/aqua.png", make_palette_png(aqua_colors))
    p.add_bytes("assets/atlasdemo/textures/trim/base_crest.png", make_paletted_base_png(16, 16, key_colors, seed=seed + 86))

    # Filtered-out texture (present on disk in custom_blocks, excluded by filter)
    p.add_bytes("assets/atlasdemo/textures/custom_blocks/excluded_tmp.png", make_png(16, 16, seed=seed + 87))

    p.add_json(
        "assets/minecraft/atlases/blocks.json",
        {
            "sources": [
                # Item sprites share the blocks atlas until 1.21.11.
                {"type": "directory", "source": "custom_blocks", "prefix": "cblk/"},
                {"type": "directory", "source": "custom_items", "prefix": "citem/"},
                {"type": "single", "resource": "atlasdemo:raw/direct_icon"},
                {"type": "single", "resource": "atlasdemo:raw/gem_source", "sprite": "atlasdemo:gem_aliased"},
                {
                    "type": "unstitch",
                    "resource": "atlasdemo:sheets/quad_sheet",
                    "divisor_x": 32,
                    "divisor_y": 32,
                    "regions": [
                        {"sprite": "atlasdemo:quad/tl", "x": 0, "y": 0, "width": 16, "height": 16},
                        {"sprite": "atlasdemo:quad/tr", "x": 16, "y": 0, "width": 16, "height": 16},
                        {"sprite": "atlasdemo:quad/bl", "x": 0, "y": 16, "width": 16, "height": 16},
                        {"sprite": "atlasdemo:quad/br", "x": 16, "y": 16, "width": 16, "height": 16},
                    ],
                },
                {
                    "type": "paletted_permutations",
                    "textures": ["atlasdemo:trim/base_crest"],
                    "palette_key": "atlasdemo:palettes/key",
                    "separator": "__",
                    "permutations": {
                        "gold": "atlasdemo:palettes/gold",
                        "aqua": "atlasdemo:palettes/aqua",
                    },
                },
                {"type": "filter", "pattern": {"namespace": "atlasdemo", "path": "cblk/excluded_.*"}},
            ]
        },
    )

    # Wire every atlas-produced sprite into models & blockstates/items so MC validates them all!
    p.add_json(
        "assets/atlasdemo/models/block/atlas_cube.json",
        {
            "parent": "minecraft:block/cube",
            "textures": {
                "north": "atlasdemo:cblk/tile_a",
                "south": "atlasdemo:cblk/tile_b",
                "east": "atlasdemo:gem_aliased",
                "west": "atlasdemo:quad/tl",
                "up": "atlasdemo:quad/tr",
                "down": "atlasdemo:trim/base_crest__gold",
                "particle": "atlasdemo:trim/base_crest__aqua",
            },
        },
    )
    p.add_json(
        "assets/atlasdemo/models/block/atlas_quad_b.json",
        {
            "parent": "minecraft:block/cube",
            "textures": {
                "north": "atlasdemo:quad/bl",
                "south": "atlasdemo:quad/br",
                "east": "atlasdemo:quad/bl",
                "west": "atlasdemo:quad/br",
                "up": "atlasdemo:quad/tl",
                "down": "atlasdemo:quad/tr",
                "particle": "atlasdemo:quad/bl",
            },
        },
    )
    p.bind_block_models("stone", ["atlasdemo:block/atlas_cube", "atlasdemo:block/atlas_quad_b"])

    p.add_json(
        "assets/atlasdemo/models/item/badge_item.json",
        {"parent": "minecraft:item/generated", "textures": {"layer0": "atlasdemo:citem/badge"}},
    )
    p.add_json(
        "assets/atlasdemo/models/item/direct_item.json",
        {"parent": "minecraft:item/generated", "textures": {"layer0": "atlasdemo:raw/direct_icon"}},
    )
    p.bind_item_models("paper", ["atlasdemo:item/badge_item", "atlasdemo:item/direct_item"])
    p.features.update(["atlases", "atlas_directory", "atlas_single", "atlas_unstitch", "atlas_paletted", "atlas_filter"])
    return p


def _recipe_09_modern_format_1_21_10(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="09_modern_format_1_21_10",
        size_tier="small",
        description="1.21.10 (v1-21-9) pack using min_format/max_format arrays, on_shelf display context, GLSL 330 shader, fonts",
        min_format=69,
        max_format=69,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("1.21.10 modern format pack", 69, 69, modern_array_style=True))
    p.add_pack_png(seed + 9)

    items = [
        p.add_item_generated("shelf", f"trophy_{i}", seed=seed + 90 + i, add_display_on_shelf=True)
        for i in range(4)
    ]
    p.bind_item_models("gold_ingot", items)

    p.add_text("assets/custom/shaders/include/color_math.glsl", make_shader_include("custom"))
    sh_path, sh_src = make_gui_fsh(69)
    p.add_text(sh_path, sh_src)
    p.features.add("shaders")

    p.add_font_suite("shelf", seed=seed + 95)
    return p


def _recipe_10_rotations_and_swap_1_21_11(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="10_rotations_and_swap_1_21_11",
        size_tier="small",
        description="1.21.11 pack with blockstate z rotation, swap_animation_scale, multi-axis element rotation, animated textures",
        min_format=75,
        max_format=75,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("1.21.11 z-rotation & swap scale", 75, 75, modern_array_style=False))

    b_models = [
        p.add_block_cube("rot", f"panel_{i}", seed=seed + 100 + i, animated_frames=4 if i == 0 else 0)
        for i in range(4)
    ]
    p.bind_block_models("bricks", b_models, allow_z_rotation=True)

    # Multi-axis element rotation model
    p.add_bytes("assets/rot/textures/block/prism.png", make_png(16, 16, seed=seed + 108))
    p.add_json(
        "assets/rot/models/block/prism.json",
        {
            "parent": "minecraft:block/block",
            "textures": {"all": "rot:block/prism", "particle": "rot:block/prism"},
            "elements": [
                {
                    "from": [3, 3, 3],
                    "to": [13, 13, 13],
                    "rotation": {"origin": [8, 8, 8], "x": 15.0, "y": 30.0},
                    "faces": {
                        d: {"texture": "#all"} for d in ("north", "south", "east", "west", "up", "down")
                    },
                }
            ],
        },
    )
    p.bind_block_models("cobblestone", ["rot:block/prism"], allow_z_rotation=True)

    i_models = [p.add_item_generated("rot", f"dagger_{i}", seed=seed + 110 + i) for i in range(3)]
    p.bind_item_models("iron_ingot", i_models, oversized_in_gui=True, swap_animation_scale=1.5)
    p.add_lang_files("rot", {"item.rot.dagger": "Rotated Dagger"}, locales=("en_us", "fr_fr", "es_es"))
    return p


def _recipe_11_texture_materials_26_1(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="11_texture_materials_26_1",
        size_tier="medium",
        description="26.1 pack with TextureMaterial objects (force_translucent), item transformations, mixed PNG color types",
        min_format=84,
        max_format=84,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("26.1 TextureMaterial pack", 84, 84))
    p.add_pack_png(seed + 11)

    b_models = [
        p.add_block_cube(
            "mat26",
            f"crystal_{i}",
            tex_size=32,
            seed=seed + 120 + i,
            alpha_mode="translucent" if i % 2 == 0 else "opaque",
            use_texture_material=(i % 2 == 0),
        )
        for i in range(8)
    ]
    p.bind_block_models("glass", b_models)

    i_models = [p.add_item_generated("mat26", f"shard_{i}", tex_size=32, seed=seed + 130 + i) for i in range(4)]
    p.add_json(
        "assets/minecraft/items/amethyst_shard.json",
        {
            "model": {
                "type": "minecraft:model",
                "model": i_models[0],
                "transformation": {
                    "translation": [0.0, 0.05, 0.0],
                    "left_rotation": [0.0, 0.0, 0.0, 1.0],
                    "right_rotation": [0.0, 0.0, 0.0, 1.0],
                    "scale": [1.0, 1.0, 1.0],
                },
            }
        },
    )
    p.bind_item_models("paper", i_models[1:])
    p.features.update(["texture_material", "item_transformation"])
    return p


def _recipe_12_full_features_26_2(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="12_full_features_26_2",
        size_tier="medium",
        description="26.2 all-features pack: blockstates, multipart, models, TextureMaterial, items, atlases, fonts, sounds, langs, shaders, pack.png, generic JSON, unknown files",
        min_format=88,
        max_format=88,
    )
    p.add_json(
        "pack.mcmeta",
        build_pack_mcmeta(
            "PackOBF full features 26.2 suite",
            88,
            88,
            extra={"custom_meta": {"version_num": 2.0, "author": "PackOBF"}},
        ),
    )
    p.add_pack_png(seed + 12, size=64)

    # Block models (including animated & TextureMaterial)
    blocks = [
        p.add_block_cube(
            "full26",
            f"block_{i}",
            tex_size=32,
            seed=seed + 140 + i,
            animated_frames=4 if i < 2 else 0,
            use_texture_material=(i == 2),
            alpha_mode="translucent" if i == 2 else "opaque",
            add_text_chunk=True,
        )
        for i in range(10)
    ]
    p.bind_block_models("stone", blocks[:5], allow_z_rotation=True)
    p.bind_block_models("dirt", blocks[5:])

    # Vanilla override (must preserve minecraft: path when renamed)
    p.add_bytes("assets/minecraft/textures/block/oak_planks.png", make_png(16, 16, seed=seed + 155))
    p.add_json(
        "assets/minecraft/models/block/oak_planks.json",
        {"parent": "minecraft:block/cube_all", "textures": {"all": "minecraft:block/oak_planks"}},
    )

    # Item models + definitions
    items = [
        p.add_item_generated("full26", f"gear_{i}", tex_size=32, seed=seed + 160 + i, add_display_on_shelf=True)
        for i in range(8)
    ]
    p.bind_item_models("stick", items[:4], oversized_in_gui=True, swap_animation_scale=1.2)
    p.bind_item_models("apple", items[4:])

    # Atlas (directory + single + unstitch)
    p.add_bytes("assets/full26/textures/extra_sprites/star.png", make_png(16, 16, seed=seed + 170))
    p.add_bytes("assets/full26/textures/sheets/badges.png", make_png(32, 16, seed=seed + 171))
    p.add_json(
        "assets/minecraft/atlases/blocks.json",
        {
            "sources": [
                {"type": "directory", "source": "extra_sprites", "prefix": "fx/"},
                {
                    "type": "unstitch",
                    "resource": "full26:sheets/badges",
                    "divisor_x": 32,
                    "divisor_y": 16,
                    "regions": [
                        {"sprite": "full26:badge/a", "x": 0, "y": 0, "width": 16, "height": 16},
                        {"sprite": "full26:badge/b", "x": 16, "y": 0, "width": 16, "height": 16},
                    ],
                },
            ]
        },
    )
    p.add_json(
        "assets/full26/models/block/badge_block.json",
        {
            "parent": "minecraft:block/cube",
            "textures": {
                "north": "full26:fx/star",
                "south": "full26:badge/a",
                "east": "full26:badge/b",
                "west": "full26:fx/star",
                "up": "full26:badge/a",
                "down": "full26:badge/b",
                "particle": "full26:fx/star",
            },
        },
    )
    p.bind_block_models("gold_block", ["full26:block/badge_block"])
    p.features.add("atlases")

    # Fonts, sounds, langs, shaders
    p.add_font_suite("full26", seed=seed + 175)
    p.add_sound_suite("full26", count=8, seed=seed + 12, include_medium=True, include_duplicates=True, include_vanilla_override=True)
    p.add_lang_files(
        "full26",
        {
            "item.full26.gear": "Full26 Gear §6★",
            "subtitles.full26.tone_000": "Synth chime",
            "subtitles.full26.tone_001": "Stereo chime",
        },
        locales=("en_us", "fr_fr", "de_de", "ja_jp"),
    )
    p.add_text("assets/custom/shaders/include/color_math.glsl", make_shader_include("custom"))
    sh_path, sh_src = make_gui_fsh(88)
    p.add_text(sh_path, sh_src)
    p.features.add("shaders")

    # Generic JSON (with .0 float numbers) + non-atlas texture + unknown text files
    p.add_json("assets/full26/custom_data/config.json", {"scale": 1.0, "threshold": 42.0, "enabled": True})
    p.add_bytes("assets/full26/textures/entity/custom_banner.png", make_png(32, 32, seed=seed + 179))
    p.add_text("LICENSE.txt", "Synthetic MIT test pack license.\n")
    p.add_text("README.txt", "Generated by tools/generate_test_packs.py\n")
    p.features.update(["generic_json", "unknown_files", "vanilla_override"])
    return p


def _recipe_13_shade_override_26_3(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="13_shade_override_26_3",
        size_tier="small",
        description="26.3 pack using shade_direction_override (no shade field), GLSL 330 gui.fsh, modern format 97",
        min_format=97,
        max_format=97,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("26.3 shade_direction_override pack", 97, 97))
    p.add_pack_png(seed + 13)

    p.add_bytes("assets/v263/textures/block/faceted.png", make_png(16, 16, seed=seed + 180))
    p.add_json(
        "assets/v263/models/block/faceted.json",
        {
            "parent": "minecraft:block/block",
            "textures": {"all": "v263:block/faceted", "particle": "v263:block/faceted"},
            "elements": [
                {
                    "from": [1, 1, 1],
                    "to": [15, 15, 15],
                    "shade_direction_override": "up",
                    "faces": {
                        d: {"texture": "#all"} for d in ("north", "south", "east", "west", "up", "down")
                    },
                }
            ],
        },
    )
    p.bind_block_models("diamond_block", ["v263:block/faceted"])

    items = [p.add_item_generated("v263", f"token_{i}", seed=seed + 182 + i) for i in range(3)]
    p.bind_item_models("emerald", items)

    p.add_text("assets/custom/shaders/include/color_math.glsl", make_shader_include("custom"))
    sh_path, sh_src = make_gui_fsh(97)
    p.add_text(sh_path, sh_src)
    p.features.update(["shaders", "shade_direction_override"])
    return p


def _recipe_14_overlays_legacy_range(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="14_overlays_legacy_range",
        size_tier="medium",
        description="Multi-version legacy pack (34..64) with 3 overlays (int, list, object formats), version-specific shaders & item definitions",
        min_format=34,
        max_format=64,
    )
    overlays = [
        build_overlay_entry("ov_1_21_1", 34, 34, 34, 64, legacy_style="int"),
        build_overlay_entry("ov_1_21_4_plus", 46, 64, 34, 64, legacy_style="list"),
        build_overlay_entry("ov_1_21_6_ubo", 63, 64, 34, 64, legacy_style="object"),
    ]
    p.add_json(
        "pack.mcmeta",
        build_pack_mcmeta(
            "Legacy multi-version overlays (1.21.1-1.21.8)",
            34,
            64,
            overlays=overlays,
            supported_formats_style="object",
        ),
    )
    p.add_pack_png(seed + 14)

    # Base block & texture (works on all versions)
    base_blk = p.add_block_cube("ovleg", "core", seed=seed + 190)
    p.bind_block_models("stone", [base_blk])

    # Shared shader include
    p.add_text("assets/custom/shaders/include/color_math.glsl", make_shader_include("custom"))

    # Overlay 1 (format 34 only): rendertype_gui.fsh + legacy item overrides + custom texture override
    p.add_block_cube("ovleg", "core", seed=seed + 191, overlay="ov_1_21_1", pattern="stripes")
    p.add_text("ov_1_21_1/assets/minecraft/shaders/include/color_math.glsl", make_shader_include("minecraft"))
    sh34_path, sh34_src = make_gui_fsh(34)
    p.add_text(f"ov_1_21_1/{sh34_path}", sh34_src)
    leg_item = p.add_item_generated("ovleg", "charm", seed=seed + 192, overlay="ov_1_21_1")
    p.bind_item_models("stick", [leg_item], overlay="ov_1_21_1", legacy_overrides=True)

    # Overlay 2 (formats 46..64): gui.fsh (non-UBO) + items/ definition + animated texture
    p.add_block_cube("ovleg", "core", seed=seed + 193, overlay="ov_1_21_4_plus", animated_frames=4)
    sh46_path, sh46_src = make_gui_fsh(46)
    p.add_text(f"ov_1_21_4_plus/{sh46_path}", sh46_src)
    mod_item = p.add_item_generated("ovleg", "charm", seed=seed + 194, overlay="ov_1_21_4_plus")
    p.bind_item_models("stick", [mod_item], overlay="ov_1_21_4_plus", legacy_overrides=False)

    # Overlay 3 (formats 63..64): gui.fsh (UBO dynamictransforms!) + extra sound
    sh63_path, sh63_src = make_gui_fsh(63)
    p.add_text(f"ov_1_21_6_ubo/{sh63_path}", sh63_src)
    p.add_sound_suite("ovleg", count=3, seed=seed + 14, overlay="ov_1_21_6_ubo", include_medium=False)

    p.features.update(["overlays", "shaders", "multi_version"])
    return p


def _recipe_15_overlays_modern_stacked(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="15_overlays_modern_stacked",
        size_tier="medium",
        description="Modern multi-version pack (69..88) with 4 stacked overlays",
        min_format=69,
        max_format=88,
    )
    overlays = [
        build_overlay_entry("ov_base_patch", 69, 88, 69, 88, modern_array_style=True),
        build_overlay_entry("ov_v1_21_11", 75, 88, 69, 88, modern_array_style=False),
        build_overlay_entry("ov_v26_base", 84, 88, 69, 88, modern_array_style=True),
        build_overlay_entry("ov_v26_modern", 88, 88, 69, 88, modern_array_style=False),
    ]
    p.add_json(
        "pack.mcmeta",
        build_pack_mcmeta("Modern stacked overlays (1.21.10-26.2)", 69, 88, overlays=overlays),
    )
    p.add_pack_png(seed + 15)

    # Base assets
    b0 = p.add_block_cube("stackov", "layered", tex_size=16, seed=seed + 200)
    b1 = p.add_block_cube("stackov", "accent", tex_size=16, seed=seed + 201)
    p.bind_block_models("stone", [b0, b1])
    i0 = p.add_item_generated("stackov", "emblem", tex_size=16, seed=seed + 202, add_display_on_shelf=True)
    p.bind_item_models("paper", [i0])
    p.add_font_suite("stackov", seed=seed + 203)
    p.add_text("assets/custom/shaders/include/color_math.glsl", make_shader_include("custom"))
    sh_path, sh_src = make_gui_fsh(69)
    p.add_text(sh_path, sh_src)

    # Overlay 1: overrides accent texture + adds lang
    p.add_block_cube("stackov", "accent", tex_size=16, seed=seed + 204, overlay="ov_base_patch", pattern="stripes")
    p.add_lang_files("stackov", {"item.stackov.emblem": "Layered Emblem"}, overlay="ov_base_patch")

    # Overlay 2: adds z-rotation & swap_animation_scale for 1.21.11+
    p.bind_block_models("stone", [b0, b1], overlay="ov_v1_21_11", allow_z_rotation=True)
    p.bind_item_models("paper", [i0], overlay="ov_v1_21_11", swap_animation_scale=0.8)

    # Overlay 3: upgrades layered block to TextureMaterial on 26.1+
    p.add_block_cube(
        "stackov",
        "layered",
        tex_size=32,
        seed=seed + 205,
        overlay="ov_v26_base",
        use_texture_material=True,
        alpha_mode="translucent",
    )

    # Overlay 4 (26.2 only): overrides shader & adds overlay-only sounds + animated texture
    p.add_block_cube("stackov", "accent", tex_size=32, seed=seed + 206, overlay="ov_v26_modern", animated_frames=4)
    p.add_sound_suite("stackov", count=4, seed=seed + 15, overlay="ov_v26_modern", include_medium=False)
    sh88_path, sh88_src = make_gui_fsh(88)
    p.add_text(f"ov_v26_modern/{sh88_path}", sh88_src)

    p.features.update(["overlays", "stacked_overlays", "shaders", "multi_version"])
    return p


def _recipe_16_overlays_cross_boundary(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="16_overlays_cross_boundary",
        size_tier="medium",
        description="Cross-boundary multi-version pack (46..88) spanning pre-65 and post-65 format rules with compatible overlays",
        min_format=46,
        max_format=88,
    )
    # Keep overlay ov_min <= 64 so both legacy (1.21.4/1.21.8) and modern (1.21.11/26.2) accept formats + min/max_format!
    overlays = [
        build_overlay_entry("ov_pre_1_21_9", 46, 64, 46, 88),
        build_overlay_entry("ov_all_span", 46, 88, 46, 88),
    ]
    p.add_json(
        "pack.mcmeta",
        build_pack_mcmeta("Cross-boundary 1.21.4-26.2 pack", 46, 88, overlays=overlays),
    )
    p.add_pack_png(seed + 16)

    b0 = p.add_block_cube("xver", "bridge", seed=seed + 210)
    b1 = p.add_block_cube("xver", "pillar", seed=seed + 211)
    p.bind_block_models("granite", [b0, b1])

    i0 = p.add_item_generated("xver", "compass_mod", seed=seed + 212)
    p.bind_item_models("bowl", [i0])

    # Pre-1.21.9 overlay overrides texture
    p.add_block_cube("xver", "bridge", seed=seed + 213, overlay="ov_pre_1_21_9", pattern="gradient")
    # Full-span overlay overrides pillar texture & adds sounds + lang
    p.add_block_cube("xver", "pillar", seed=seed + 214, overlay="ov_all_span", animated_frames=4)
    p.add_sound_suite("xver", count=4, seed=seed + 16, overlay="ov_all_span", include_medium=False)
    p.add_lang_files("xver", {"item.xver.compass_mod": "Bridge Relic"}, overlay="ov_all_span")

    p.features.update(["overlays", "cross_boundary_versions", "multi_version"])
    return p


def _recipe_17_sounds_heavy_26_2(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="17_sounds_heavy_26_2",
        size_tier="medium",
        description="Sound-heavy 26.2 pack with 48 distinct mono/stereo/2.2s Ogg Vorbis files across 3 namespaces + duplicates",
        min_format=88,
        max_format=88,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("Sounds heavy 26.2 pack", 88, 88))
    p.add_sound_suite("sfx_a", count=24, seed=seed + 170, include_medium=True, include_duplicates=True, include_vanilla_override=True)
    p.add_sound_suite("sfx_b", count=24, seed=seed + 171, include_medium=True, include_duplicates=True)
    p.add_lang_files(
        "sfx_a",
        {f"subtitles.sfx_a.tone_{i:03d}": f"Audio A #{i}" for i in range(24)},
    )
    p.add_lang_files(
        "sfx_b",
        {f"subtitles.sfx_b.tone_{i:03d}": f"Audio B #{i}" for i in range(24)},
    )
    p.features.update(["sounds_heavy", "renamer_wraparound", "deduplication"])
    return p


def _recipe_18_fonts_and_langs_26_2(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="18_fonts_and_langs_26_2",
        size_tier="small",
        description="Fonts & languages 26.2 pack with multiple bitmap grids, space advances, font references, and 6 locales",
        min_format=88,
        max_format=88,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("Fonts and languages 26.2 pack", 88, 88))
    p.add_font_suite("typo", seed=seed + 220)

    # Second bitmap font with filter and custom height/ascent
    p.add_bytes("assets/typo/textures/font/wide.png", make_png(64, 32, seed=seed + 221, pattern="stripes"))
    p.add_json(
        "assets/typo/font/wide.json",
        {
            "providers": [
                {
                    "type": "bitmap",
                    "file": "typo:font/wide.png",
                    "height": 12,
                    "ascent": 9,
                    "chars": ["\uE100\uE101\uE102\uE103", "\uE104\uE105\uE106\uE107"],
                    "filter": {"uniform": False, "jp": False},
                },
                {"type": "reference", "id": "typo:hud"},
            ]
        },
    )
    p.add_lang_files(
        "typo",
        {
            "packobf.title": "§bPackOBF §lFont Test",
            "packobf.glyphs": "\uE000 \uE001 \uE100",
            "packobf.unicode": "こんにちは • Здравствуй • Héllo",
        },
        locales=("en_us", "fr_fr", "de_de", "ja_jp", "es_es", "pt_br"),
    )
    return p


def _recipe_19_png_variants_and_dedup_26_2(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="19_png_variants_and_dedup_26_2",
        size_tier="medium",
        description="26.2 pack covering all PNG color types (RGBA, RGB, Gray, Gray+Alpha, Indexed PLTE+tRNS), tEXt chunks, sizes 8..256, and duplicate payloads",
        min_format=88,
        max_format=88,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("PNG variants and deduplication pack", 88, 88))
    p.add_pack_png(seed + 19, size=64)

    variants = [
        ("rgba_opaque_8", 8, 6, "checker", "opaque"),
        ("rgba_trans_16", 16, 6, "gradient", "translucent"),
        ("rgba_border_32", 32, 6, "border", "transparent_border"),
        ("rgb_stripes_64", 64, 2, "stripes", "opaque"),
        ("rgb_noise_128", 128, 2, "noise", "opaque"),
        ("gray_32", 32, 0, "stripes", "opaque"),
        ("gray_alpha_32", 32, 4, "checker", "transparent_border"),
        ("indexed_opaque_32", 32, 3, "checker", "opaque"),
        ("indexed_trns_64", 64, 3, "stripes", "transparent_border"),
        ("rgba_hd_256", 256, 6, "checker", "opaque"),
    ]
    model_ids: list[str] = []
    for idx, (label, sz, ctype, pat, amode) in enumerate(variants):
        mid = p.add_block_cube(
            "pngtest",
            label,
            tex_size=sz,
            seed=seed + 230 + idx,
            color_type=ctype,
            pattern=pat,
            alpha_mode=amode,
            add_text_chunk=True,
        )
        model_ids.append(mid)

    # Intentional duplicate PNGs & duplicate text files to exercise ZIP deduplication
    dup_png = make_png(64, 64, seed=seed + 250, color_type=6, pattern="noise")
    for idx in range(6):
        name = f"dup_block_{idx}"
        p.add_bytes(f"assets/pngtest/textures/block/{name}.png", dup_png)
        p.add_json(
            f"assets/pngtest/models/block/{name}.json",
            {"parent": "minecraft:block/cube_all", "textures": {"all": f"pngtest:block/{name}"}},
        )
        model_ids.append(f"pngtest:block/{name}")

    p.bind_block_models("stone", model_ids)

    # Non-atlas textures + vanilla override
    p.add_bytes("assets/pngtest/textures/entity/banner_tex.png", make_png(64, 64, seed=seed + 251, color_type=6))
    p.add_bytes("assets/pngtest/textures/gui/panel.png", make_png(64, 64, seed=seed + 252, color_type=6))
    p.add_bytes("assets/minecraft/textures/block/dirt.png", make_png(16, 16, seed=seed + 253, color_type=2))

    shared_note = "Repeated text payload for OptimizedZipWriter deduplication testing.\n" * 20
    p.add_text("docs/note_a.txt", shared_note)
    p.add_text("docs/note_b.txt", shared_note)
    p.add_text("docs/note_c.txt", shared_note)
    p.features.update(["png_color_types", "deduplication", "vanilla_override"])
    return p


def _recipe_20_high_asset_count_renamer_stress_26_2(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="20_high_asset_count_renamer_stress_26_2",
        size_tier="medium",
        description="26.2 stress pack with 60 block models/textures, 60 item models/textures, 45 sounds, dotted filenames, nested dirs across 4 namespaces (forces renamer past 39-char wraparound)",
        min_format=88,
        max_format=88,
        pretty_json=False,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("Renamer stress pack (165+ custom assets)", 88, 88))

    namespaces = ["ns_a", "ns_b", "ns_c", "ns_d"]
    block_models: list[str] = []
    for i in range(60):
        ns = namespaces[i % len(namespaces)]
        # Mix dotted filenames and nested subdirectories (valid MC [a-z0-9/._-])
        sub = f"tier{i % 3}/sub/blk.v{i:02d}" if i % 2 == 0 else f"flat_blk_{i:02d}"
        mid = p.add_block_cube(ns, sub, tex_size=16, seed=seed + 300 + i)
        block_models.append(mid)

    # Distribute across several vanilla blocks
    for chunk_idx, vblock in enumerate(SIMPLE_VANILLA_BLOCKS[:6]):
        chunk = block_models[chunk_idx * 10 : (chunk_idx + 1) * 10]
        p.bind_block_models(vblock, chunk)

    item_models: list[str] = []
    for i in range(60):
        ns = namespaces[i % len(namespaces)]
        sub = f"cat{i % 3}/itm.mk{i:02d}" if i % 2 == 0 else f"plain_itm_{i:02d}"
        mid = p.add_item_generated(ns, sub, tex_size=16, seed=seed + 400 + i)
        item_models.append(mid)

    for chunk_idx, vitem in enumerate(SIMPLE_VANILLA_ITEMS[:6]):
        chunk = item_models[chunk_idx * 10 : (chunk_idx + 1) * 10]
        p.bind_item_models(vitem, chunk)

    p.add_sound_suite("ns_a", count=45, seed=seed + 20, include_medium=False, include_duplicates=True)
    p.features.update(["renamer_wraparound", "multi_namespace", "dotted_paths", "nested_paths"])
    return p


def _recipe_21_large_hd_textures_26_2(seed: int, size_scale: float = 1.0) -> PackBuilder:
    p = PackBuilder(
        name="21_large_hd_textures_26_2",
        size_tier="large",
        description="Large multi-MB 26.2 HD resource pack (128x128, 256x256, 512x512 textures, animated HD strips, overlays, sounds)",
        min_format=88,
        max_format=88,
        pretty_json=False,
    )
    overlays = [build_overlay_entry("hd_overlay", 88, 88, 88, 88)]
    p.add_json("pack.mcmeta", build_pack_mcmeta("Large HD 26.2 pack", 88, 88, overlays=overlays))
    p.add_pack_png(seed + 21, size=128)

    n_512 = max(2, int(round(4 * size_scale)))
    n_256 = max(4, int(round(12 * size_scale)))
    n_128 = max(8, int(round(20 * size_scale)))

    block_models: list[str] = []
    # 512x512 noisy RGB textures (~750 KB each compressed at level 1 -> ~3 MB total)
    for i in range(n_512):
        mid = p.add_block_cube("hdpack", f"ultra_{i:02d}", tex_size=512, seed=seed + 500 + i, color_type=2, pattern="noise")
        block_models.append(mid)
    # 256x256 mixed noise/checker/gradient RGBA & RGB
    for i in range(n_256):
        pat = "noise" if i % 2 == 0 else "stripes"
        ctype = 6 if i % 3 == 0 else 2
        mid = p.add_block_cube("hdpack", f"high_{i:02d}", tex_size=256, seed=seed + 550 + i, color_type=ctype, pattern=pat)
        block_models.append(mid)
    # 128x128 + animated 128x512 strips
    for i in range(n_128):
        mid = p.add_block_cube(
            "hdpack",
            f"med_{i:02d}",
            tex_size=128,
            seed=seed + 600 + i,
            animated_frames=4 if i < 2 else 0,
            pattern="checker" if i % 2 == 0 else "noise",
        )
        block_models.append(mid)

    # Bind across vanilla blocks
    per_block = max(1, math.ceil(len(block_models) / 8))
    for idx, vblock in enumerate(SIMPLE_VANILLA_BLOCKS[:8]):
        chunk = block_models[idx * per_block : (idx + 1) * per_block]
        if chunk:
            p.bind_block_models(vblock, chunk)

    # HD items (128x128)
    item_models = [
        p.add_item_generated("hdpack", f"icon_{i:02d}", tex_size=128, seed=seed + 650 + i, pattern="noise")
        for i in range(max(4, int(round(10 * size_scale))))
    ]
    p.bind_item_models("diamond_sword", item_models)

    # Overlay HD override + sounds + shader
    p.add_block_cube("hdpack", "high_00", tex_size=256, seed=seed + 699, overlay="hd_overlay", pattern="noise")
    p.add_sound_suite("hdpack", count=10, seed=seed + 21, include_medium=True)
    p.add_text("assets/custom/shaders/include/color_math.glsl", make_shader_include("custom"))
    sh_path, sh_src = make_gui_fsh(88)
    p.add_text(sh_path, sh_src)
    p.features.update(["large_hd", "overlays", "shaders"])
    return p


def _recipe_22_large_multi_version_26_1_to_26_3(seed: int, size_scale: float = 1.0) -> PackBuilder:
    p = PackBuilder(
        name="22_large_multi_version_26_1_to_26_3",
        size_tier="large",
        description="Large multi-version pack (26.1..26.3) with TextureMaterial, 26.3 shade_direction_override overlay, HD textures, atlases, fonts, sounds, GLSL 330 shaders",
        min_format=84,
        max_format=97,
        pretty_json=False,
    )
    overlays = [
        build_overlay_entry("ov_26_2_extra", 88, 97, 84, 97),
        build_overlay_entry("ov_26_3_shade", 97, 97, 84, 97),
    ]
    p.add_json("pack.mcmeta", build_pack_mcmeta("Large 26.1-26.3 multi-version pack", 84, 97, overlays=overlays))
    p.add_pack_png(seed + 22, size=128)

    n_hd = max(4, int(round(10 * size_scale)))
    block_models: list[str] = []
    for i in range(n_hd):
        mid = p.add_block_cube(
            "mvhd",
            f"slab_{i:02d}",
            tex_size=256,
            seed=seed + 700 + i,
            color_type=6 if i % 2 == 0 else 2,
            pattern="noise" if i < 6 else "gradient",
            use_texture_material=(i % 3 == 0),
            alpha_mode="translucent" if i % 3 == 0 else "opaque",
        )
        block_models.append(mid)
    p.bind_block_models("stone", block_models[: len(block_models) // 2], allow_z_rotation=True)
    p.bind_block_models("diorite", block_models[len(block_models) // 2 :])

    # 26.2+ overlay overrides a texture & adds animated strip
    p.add_block_cube("mvhd", "slab_00", tex_size=128, seed=seed + 740, overlay="ov_26_2_extra", animated_frames=4)

    # 26.3-only overlay uses shade_direction_override
    p.add_bytes("ov_26_3_shade/assets/mvhd/textures/block/prism263.png", make_png(64, 64, seed=seed + 750))
    p.add_json(
        "ov_26_3_shade/assets/mvhd/models/block/prism263.json",
        {
            "parent": "minecraft:block/block",
            "textures": {"all": "mvhd:block/prism263", "particle": "mvhd:block/prism263"},
            "elements": [
                {
                    "from": [2, 2, 2],
                    "to": [14, 14, 14],
                    "shade_direction_override": "north",
                    "faces": {d: {"texture": "#all"} for d in ("north", "south", "east", "west", "up", "down")},
                }
            ],
        },
    )
    p.bind_block_models("obsidian", ["mvhd:block/prism263"], overlay="ov_26_3_shade")

    items = [p.add_item_generated("mvhd", f"sigil_{i:02d}", tex_size=64, seed=seed + 760 + i) for i in range(12)]
    p.bind_item_models("nether_star", items, swap_animation_scale=1.1)

    p.add_font_suite("mvhd", seed=seed + 780)
    p.add_sound_suite("mvhd", count=12, seed=seed + 22, include_medium=True, include_duplicates=True)
    p.add_lang_files("mvhd", {"item.mvhd.sigil": "Multi-Version Sigil"}, locales=("en_us", "fr_fr"))
    p.add_text("assets/custom/shaders/include/color_math.glsl", make_shader_include("custom"))
    sh_path, sh_src = make_gui_fsh(84)
    p.add_text(sh_path, sh_src)
    modern_path, modern_src = make_gui_fsh(97)
    p.add_text(f"ov_26_3_shade/{modern_path}", modern_src)
    p.features.update(["large_hd", "overlays", "multi_version", "shaders", "texture_material", "shade_direction_override"])
    return p


def _recipe_23_features_26_4(seed: int) -> PackBuilder:
    p = PackBuilder(
        name="23_features_26_4",
        size_tier="small",
        description="26.4 / 26.4.1 pack using modern format 104, 26.4 vanilla overrides, TextureMaterial, shade_direction_override, and GLSL 330 #include gui.fsh",
        min_format=104,
        max_format=104,
    )
    p.add_json("pack.mcmeta", build_pack_mcmeta("26.4 / 26.4.1 features pack", 104, 104))
    p.add_pack_png(seed + 23)

    # 26.4 vanilla block model + texture override (must keep minecraft: path when renamed)
    p.add_bytes("assets/minecraft/textures/block/polished_calcite.png", make_png(16, 16, seed=seed + 800))
    p.add_json(
        "assets/minecraft/models/block/polished_calcite.json",
        {"parent": "minecraft:block/cube_all", "textures": {"all": "minecraft:block/polished_calcite"}},
    )

    # Custom block using 26.3+ shade_direction_override + TextureMaterial bound to a 26.4 vanilla block
    p.add_bytes(
        "assets/v264/textures/block/glacier.png",
        make_png(16, 16, seed=seed + 801, alpha_mode="translucent"),
    )
    p.add_json(
        "assets/v264/models/block/glacier.json",
        {
            "parent": "minecraft:block/block",
            "textures": {
                "all": {"sprite": "v264:block/glacier", "force_translucent": True},
                "particle": "v264:block/glacier",
            },
            "elements": [
                {
                    "from": [1, 1, 1],
                    "to": [15, 15, 15],
                    "shade_direction_override": "up",
                    "faces": {
                        d: {"texture": "#all"} for d in ("north", "south", "east", "west", "up", "down")
                    },
                }
            ],
        },
    )
    p.bind_block_models("chiseled_packed_ice", ["v264:block/glacier"], allow_z_rotation=True)

    items = [p.add_item_generated("v264", f"shard_{i}", seed=seed + 805 + i, add_display_on_shelf=True) for i in range(3)]
    p.bind_item_models("ice_crystal", items, oversized_in_gui=True, swap_animation_scale=1.15)

    # Sound suite + 26.4 vanilla sound override
    p.add_sound_suite("v264", count=3, seed=seed + 23)
    p.add_bytes("assets/minecraft/sounds/block/blue_ice/break1.ogg", make_ogg("mono_short", serial=seed + 820))

    p.add_text("assets/custom/shaders/include/color_math.glsl", make_shader_include("custom"))
    sh_path, sh_src = make_gui_fsh(104)
    p.add_text(sh_path, sh_src)
    p.features.update(["shaders", "shade_direction_override", "texture_material", "vanilla_override"])
    return p


# ---------------------------------------------------------------------------
# Randomized valid resource pack synthesizer (--extra-random N)
# ---------------------------------------------------------------------------

def generate_random_pack(index: int, seed: int, size_scale: float = 1.0) -> PackBuilder:
    """Synthesize a random, valid Minecraft resource pack across random version/size/feature axes."""
    rng = random.Random(seed * 9973 + index * 101)
    ver_keys = list(VERSIONS.keys())

    # Pick single version or multi-version range (keep multi-version ranges valid)
    if rng.random() < 0.65:
        v = VERSIONS[rng.choice(ver_keys)]
        mc_versions = [v.mc_version]
        min_fmt = max_fmt = v.pack_format
    else:
        # Either legacy range (<=64) or modern range (>=69)
        if rng.random() < 0.4:
            pool = [v for v in VERSIONS.values() if v.pack_format <= 64]
        else:
            pool = [v for v in VERSIONS.values() if v.pack_format >= 69]
        a, b = sorted(rng.sample(range(len(pool)), 2))
        chosen = pool[a : b + 1]
        mc_versions = [c.mc_version for c in chosen]
        min_fmt = chosen[0].pack_format
        max_fmt = chosen[-1].pack_format

    size_tier = rng.choice(["tiny", "small", "medium", "large"])
    tex_size_map = {"tiny": 8, "small": 16, "medium": 32, "large": 128}
    count_map = {"tiny": 2, "small": 8, "medium": 20, "large": max(12, int(24 * size_scale))}
    tex_size = tex_size_map[size_tier]
    asset_count = count_map[size_tier]

    ns = f"rnd{index:02d}"
    p = PackBuilder(
        name=f"rnd_{index:02d}_{size_tier}_{mc_versions[-1].replace('.', '_')}",
        size_tier=size_tier,
        description=f"Randomized valid pack #{index} ({size_tier}, formats {min_fmt}..{max_fmt})",
        min_format=min_fmt,
        max_format=max_fmt,
        pretty_json=rng.choice([True, False]),
    )

    overlays: list[dict[str, Any]] = []
    ov_name = None
    if rng.random() < 0.5:
        ov_name = rng.choice([f"ov_{index}", f"ov_tier_{index}"])
        overlays.append(build_overlay_entry(ov_name, min_fmt, max_fmt, min_fmt, max_fmt))
        p.features.add("overlays")

    if rng.random() < 0.7:
        p.add_pack_png(seed + index * 17, size=16 if size_tier == "tiny" else 32)

    # Blocks
    block_models: list[str] = []
    first_frames = 0
    for i in range(asset_count):
        pat = rng.choice(["checker", "stripes", "gradient", "noise", "solid"])
        ctype = rng.choice([6, 2, 3, 0])
        anim = 4 if (i == 0 and rng.random() < 0.5 and tex_size <= 64) else 0
        if i == 0:
            first_frames = anim
        use_mat = min_fmt >= 84 and rng.random() < 0.25
        mid = p.add_block_cube(
            ns,
            f"b_{i:02d}",
            tex_size=tex_size,
            seed=rng.randrange(1_000_000),
            color_type=ctype,
            pattern=pat,
            animated_frames=anim,
            use_texture_material=use_mat,
        )
        block_models.append(mid)

    vblocks = rng.sample(SIMPLE_VANILLA_BLOCKS, min(3, len(block_models)))
    for i, vb in enumerate(vblocks):
        chunk = block_models[i :: len(vblocks)]
        if chunk:
            p.bind_block_models(vb, chunk, allow_z_rotation=(min_fmt >= 75 and rng.random() < 0.5))

    # Items (compatible with min_fmt..max_fmt!)
    item_models = [
        p.add_item_generated(
            ns,
            f"it_{i:02d}",
            tex_size=min(tex_size, 64),
            seed=rng.randrange(1_000_000),
            add_display_on_shelf=(min_fmt >= 69),
        )
        for i in range(max(1, asset_count // 2))
    ]
    vitem = rng.choice(SIMPLE_VANILLA_ITEMS)
    if max_fmt <= 42:
        p.bind_item_models(vitem, item_models, legacy_overrides=True)
    elif min_fmt >= 46:
        p.bind_item_models(
            vitem,
            item_models,
            legacy_overrides=False,
            oversized_in_gui=(min_fmt >= 63 and rng.random() < 0.5),
            swap_animation_scale=(1.25 if min_fmt >= 75 and rng.random() < 0.5 else None),
        )
    else:
        # Cross 1.21.3/1.21.4 boundary: bind legacy override only
        p.bind_item_models(vitem, item_models, legacy_overrides=True)

    # Optional features
    if rng.random() < 0.6:
        p.add_font_suite(ns, seed=rng.randrange(1_000_000))
    if rng.random() < 0.6:
        p.add_sound_suite(ns, count=max(2, asset_count // 4), seed=rng.randrange(1_000_000), include_medium=(size_tier in ("medium", "large")))
    if rng.random() < 0.7:
        p.add_lang_files(ns, {f"pack.{ns}.name": p.description}, locales=("en_us", "fr_fr") if rng.random() < 0.5 else ("en_us",))

    # For 26.3 and later, override the older shader interface in an overlay.
    same_shader_era = (
        (min_fmt == max_fmt == 34)
        or (42 <= min_fmt and max_fmt <= 55)
        or (63 <= min_fmt and max_fmt <= 64)
        or (min_fmt >= 69)
    )
    if same_shader_era and rng.random() < 0.5:
        include_ns = "minecraft" if min_fmt == 34 else ns
        include_id = f"{include_ns}:color_math.glsl"
        p.add_text(f"assets/{include_ns}/shaders/include/color_math.glsl", make_shader_include(include_ns))
        sh_path, sh_src = make_gui_fsh(min_fmt, include_id=include_id)
        p.add_text(sh_path, sh_src)
        if min_fmt < 97 <= max_fmt:
            overlays.append(build_overlay_entry("ov_spirv", 97, max_fmt, min_fmt, max_fmt))
            modern_path, modern_src = make_gui_fsh(97, include_id=include_id)
            p.add_text(f"ov_spirv/{modern_path}", modern_src)
            p.features.add("overlays")
        p.features.add("shaders")

    p.add_json("pack.mcmeta", build_pack_mcmeta(p.description, min_fmt, max_fmt, overlays=overlays or None))
    if ov_name:
        # A square override would inherit the base strip's animation metadata.
        p.add_block_cube(
            ns, "b_00", tex_size=tex_size, seed=rng.randrange(1_000_000),
            overlay=ov_name, pattern="stripes", animated_frames=first_frames,
        )

    return p


NAMED_RECIPES: list[tuple[str, Callable[..., PackBuilder]]] = [
    ("01_tiny_minimal_26_2", _recipe_01_tiny_minimal_26_2),
    ("02_tiny_minimal_1_21_4", _recipe_02_tiny_minimal_1_21_4),
    ("03_legacy_1_21_1_overrides", _recipe_03_legacy_1_21_1_overrides),
    ("04_legacy_1_21_3_light_emission", _recipe_04_legacy_1_21_3_light_emission),
    ("05_items_kitchen_sink_1_21_4", _recipe_05_items_kitchen_sink_1_21_4),
    ("06_blockstates_multipart_1_21_5", _recipe_06_blockstates_multipart_1_21_5),
    ("07_shaders_and_filter_1_21_6", _recipe_07_shaders_and_filter_1_21_6),
    ("08_atlases_all_sources_1_21_8", _recipe_08_atlases_all_sources_1_21_8),
    ("09_modern_format_1_21_10", _recipe_09_modern_format_1_21_10),
    ("10_rotations_and_swap_1_21_11", _recipe_10_rotations_and_swap_1_21_11),
    ("11_texture_materials_26_1", _recipe_11_texture_materials_26_1),
    ("12_full_features_26_2", _recipe_12_full_features_26_2),
    ("13_shade_override_26_3", _recipe_13_shade_override_26_3),
    ("14_overlays_legacy_range", _recipe_14_overlays_legacy_range),
    ("15_overlays_modern_stacked", _recipe_15_overlays_modern_stacked),
    ("16_overlays_cross_boundary", _recipe_16_overlays_cross_boundary),
    ("17_sounds_heavy_26_2", _recipe_17_sounds_heavy_26_2),
    ("18_fonts_and_langs_26_2", _recipe_18_fonts_and_langs_26_2),
    ("19_png_variants_and_dedup_26_2", _recipe_19_png_variants_and_dedup_26_2),
    ("20_high_asset_count_renamer_stress_26_2", _recipe_20_high_asset_count_renamer_stress_26_2),
    ("21_large_hd_textures_26_2", _recipe_21_large_hd_textures_26_2),
    ("22_large_multi_version_26_1_to_26_3", _recipe_22_large_multi_version_26_1_to_26_3),
    ("23_features_26_4", _recipe_23_features_26_4),
]


def human_size(num_bytes: int) -> str:
    value = float(num_bytes)
    for unit in ("B", "KB", "MB", "GB"):
        if value < 1024 or unit == "GB":
            return f"{value:.1f} {unit}" if unit != "B" else f"{int(value)} B"
        value /= 1024.0
    return f"{num_bytes} B"


def parse_args() -> argparse.Namespace:
    default_out = Path(__file__).resolve().parent / "generated_packs"
    parser = argparse.ArgumentParser(
        description="Generate a diverse suite of valid Minecraft resource pack ZIPs for PackOBF testing."
    )
    parser.add_argument(
        "-o",
        "--output-dir",
        type=Path,
        default=default_out,
        help=f"directory to write generated ZIPs and manifest.json (default: {default_out})",
    )
    parser.add_argument(
        "--seed",
        type=int,
        default=42,
        help="deterministic RNG seed (default: 42)",
    )
    parser.add_argument(
        "--filter",
        default="",
        help="only generate named packs whose name contains this substring",
    )
    parser.add_argument(
        "--extra-random",
        type=int,
        default=0,
        help="number of additional randomized valid resource packs to synthesize",
    )
    parser.add_argument(
        "--size-scale",
        type=float,
        default=1.0,
        help="scale factor for large HD pack counts (e.g. 0.5 for faster/smaller, 2.0 for huge stress packs)",
    )
    parser.add_argument(
        "--clean",
        action="store_true",
        help="remove existing *.zip files and manifest.json in output-dir before generating",
    )
    parser.add_argument(
        "--list",
        action="store_true",
        help="list available named pack recipes and exit",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_args()

    if args.list:
        for name, _ in NAMED_RECIPES:
            print(name)
        return 0

    out_dir: Path = args.output_dir.expanduser().resolve()
    out_dir.mkdir(parents=True, exist_ok=True)

    if args.clean:
        for existing in out_dir.glob("*.zip"):
            existing.unlink()
        (out_dir / "manifest.json").unlink(missing_ok=True)

    builders: list[PackBuilder] = []
    for name, fn in NAMED_RECIPES:
        if args.filter and args.filter.lower() not in name.lower():
            continue
        if name in ("21_large_hd_textures_26_2", "22_large_multi_version_26_1_to_26_3"):
            builders.append(fn(args.seed, size_scale=args.size_scale))
        else:
            builders.append(fn(args.seed))

    for i in range(1, args.extra_random + 1):
        builders.append(generate_random_pack(i, args.seed, size_scale=args.size_scale))

    manifest_entries: list[dict[str, Any]] = []
    total_bytes = 0

    print(f"Generating {len(builders)} valid Minecraft resource packs into {out_dir} ...")
    for builder in builders:
        zip_name = f"{builder.name}.zip"
        zip_path = out_dir / zip_name
        size_bytes, file_count = builder.write_zip(zip_path)
        total_bytes += size_bytes

        target_versions = [VERSIONS[v].packobf_target for v in builder.mc_versions if v in VERSIONS]
        entry = {
            "name": builder.name,
            "file": zip_name,
            "mc_versions": builder.mc_versions,
            "default_mc_version": builder.mc_versions[-1],
            "packobf_target_versions": target_versions,
            "min_format": builder.min_format,
            "max_format": builder.max_format,
            "size_tier": builder.size_tier,
            "size_bytes": size_bytes,
            "file_count": file_count,
            "features": sorted(builder.features),
            "has_shaders": "shaders" in builder.features,
            "has_overlays": "overlays" in builder.features,
            "has_sounds": "sounds" in builder.features,
            "description": builder.description,
        }
        manifest_entries.append(entry)
        print(
            f"  {builder.name:40s}  {human_size(size_bytes):>9s}  {file_count:4d} files  "
            f"MC={','.join(builder.mc_versions):22s}  [{builder.size_tier}]"
        )

    manifest = {
        "generated_at": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "seed": args.seed,
        "size_scale": args.size_scale,
        "pack_count": len(manifest_entries),
        "total_bytes": total_bytes,
        "packs": manifest_entries,
    }
    manifest_path = out_dir / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"\nDone: {len(manifest_entries)} packs ({human_size(total_bytes)} total). Manifest: {manifest_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
