# How to test resource packs

> [!WARNING]
> You must have Python 3.10+ installed to use the testing scripts in [`/tools/`](/tools/).

## Testing a single resource pack in Minecraft

PackOBF includes [`tools/mc-test-resource-pack/script.py`](/tools/mc-test-resource-pack/script.py), which launches a vanilla Minecraft client with a resource pack ZIP enabled and prints resource-pack loading logs to the console:

```bash
python3 tools/mc-test-resource-pack/script.py <path-to-your-resource-pack> --version <version>
```

The script waits for Minecraft to load the selected pack and create the block atlas, then closes the client after 1.2 seconds of log silence. Change the delay with `--settle-seconds` or leave the client running with `--keep-open`. Automatic runs exit with an error on a failed reload or after a 60-second timeout.

## Generating a suite of valid test resource packs

[`tools/generate_test_packs.py`](/tools/generate_test_packs.py) generates a deterministic suite of 23 valid synthetic Minecraft resource pack ZIPs (plus a `manifest.json`) into `tools/generated_packs/` using only the Python standard library (no Pillow or FFmpeg required):

```bash
python3 tools/generate_test_packs.py
```

The generated packs vary across:
- **Sizes:** tiny (~1 KB) to multi-MB HD packs (up to 512×512 textures, scalable via `--size-scale`).
- **Minecraft versions:** all versions supported by PackOBF (`1.21.1` through `26.4.1`), plus legacy, modern, and cross-boundary multi-version packs.
- **Overlays:** legacy `formats` (`int`, `list`, `object`), modern `min_format`/`max_format` (`int` and `[major, minor]`), stacked overlays, and cross-version overlays. Vanilla requires a single directory name for each overlay.
- **Features:** blockstates (`variants`, weighted lists, `z` rotation, `multipart` with `OR`/`AND`), models (parent chains, custom elements, rotations, legacy `overrides`, `light_emission`, `TextureMaterial`, `shade_direction_override`, `on_shelf`), item definitions (`model`/tints, `composite`, `condition`, `select`, `range_dispatch`, `special`, `empty`, `oversized_in_gui`, `swap_animation_scale`), all 5 atlas source types (`directory`, `single`, `unstitch`, `paletted_permutations`, `filter`), fonts (`bitmap`, `space`, `reference`), valid mono/stereo/2.2s Ogg Vorbis sounds and `sounds.json` events, languages, animated `.png.mcmeta` strips, PNG color types (RGBA/RGB/Gray/Gray+Alpha/Indexed+tRNS + `tEXt` chunks), version-accurate core shaders (`gui.fsh` / `rendertype_gui.fsh` with `#moj_import` through 26.2 and `#include` in 26.3+), `filter.block`, duplicate payloads, and high-count (>40 asset) multi-namespace packs that exercise renamer wraparound.

Useful options:
- `--extra-random <N>` — Synthesize `N` additional randomized valid packs on top of the 23 named packs.
- `--size-scale <float>` — Scale large HD pack asset counts (e.g. `0.5` for smaller/faster packs, `2.0` for heavier stress packs).
- `--filter <text>` — Generate only named packs whose name contains `<text>`.
- `--seed <int>` — Change the deterministic RNG seed (default: `42`).
- `--clean` — Remove existing `.zip` files and `manifest.json` in the output directory first.
- `--list` — Print all available named pack recipes and exit.

## Automatically running PackOBF and testing in Minecraft

[`tools/test_packs_in_mc.py`](/tools/test_packs_in_mc.py) runs `packobf_cli` in parallel across the generated (or custom) resource packs (with per-pack `--cache-file` reuse and canonical ZIP content deduplication), validates PackOBF output and ZIP Central Directory/LFH integrity, prepares each unique Minecraft version once, and tests packs concurrently via persistent hot-reload Minecraft workers ([`tools/mc-test-resource-pack/PackReloadAgent.java`](/tools/mc-test-resource-pack/PackReloadAgent.java), with automatic fallback to isolated one-shot launches):

```bash
python3 tools/test_packs_in_mc.py
```

The runner prepares versions serially because they share Java installations and Minecraft assets. If agent compilation or mappings are unavailable, it launches an isolated client for each pack on that version.

If `tools/generated_packs/` does not exist yet, the runner automatically invokes `tools/generate_test_packs.py` first. Per-case logs, PackOBF caches, and a JSON summary are saved to `tools/test_runs/` (gitignored).

### Built-in PackOBF profiles (`--profiles`)

| Profile | Flags passed to `packobf_cli` |
| --- | --- |
| `fast` | `-c fast` |
| `normal` | `-c normal` |
| `rename` | `-c fast -r` |
| `best-fast` | `-c fast -r -b -C` |
| `best` | `-p best` |
| `ultra` | `-p ultra` |
| `obf-shaders` | `-c fast -r -b -C -S balanced` |
| `obf-shaders-aggressive` | `-c fast -r -b -C -S aggressive` |
| `target` | `-c fast -r -b -C -S balanced -t <target-version>` |

The default is `--profiles obf-shaders,target`. Use `--packobf-args "..."` to pass custom flags instead.

### Common examples

```bash
# Test only packs compatible with Minecraft 26.2 (avoids downloading older MC versions)
python3 tools/test_packs_in_mc.py --mc-versions 26.2

# Test one client per supported format in each generated pack’s declared range
python3 tools/test_packs_in_mc.py --all-versions

# Select a specific patch release that shares a format with another client
python3 tools/test_packs_in_mc.py --mc-versions 1.21.2

# Test un-obfuscated packs alongside the outputs and stream Minecraft logs live
python3 tools/test_packs_in_mc.py --also-test-original -v

# Run PackOBF + ZIP validation only (headless / without launching Minecraft)
python3 tools/test_packs_in_mc.py --skip-minecraft --profiles fast,rename,best-fast,obf-shaders,target

# Test specific custom resource pack ZIPs
python3 tools/test_packs_in_mc.py path/to/pack1.zip path/to/pack2.zip --mc-versions 26.2
```

Other useful flags: `--build` / `--debug-build` / `--packobf-bin <path>`, `--packobf-jobs <N>`, `--mc-jobs <N>`, `--no-reuse-client`, `--no-cache`, `--no-dedup`, `--verify-install`, `--filter <text>`, `--size-tier <tiny|small|medium|large>`, `--fail-on-packobf-warnings`, `--strict-mc-warnings`, `--keep-outputs`, `--stop-on-fail`, `--timeout <seconds>`.
