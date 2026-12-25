# PackOBF Testing Tools

Python scripts for generating diverse valid Minecraft resource packs, processing them with PackOBF, and verifying them in a real Minecraft client.

## Contents

- `generate_test_packs.py` — Generates a suite of 23+ valid Minecraft resource pack ZIPs covering different sizes (tiny to multi-MB HD), Minecraft versions (`1.21.1` through `26.4.1` + multi-version ranges), overlays (legacy, modern, stacked, cross-boundary), and features (blockstates/multipart, models, item definitions, all 5 atlas source types, fonts, Ogg Vorbis sounds, languages, animated textures, PNG color types, vanilla core shaders with `#moj_import` or `#include`, resource filters, deduplication, and renamer wraparound). Uses only the Python standard library.
- `test_packs_in_mc.py` — Runs `packobf_cli` in parallel (with per-pack cache reuse and canonical ZIP deduplication) and verifies packs concurrently in Minecraft via persistent hot-reload workers (`mc-test-resource-pack/PackReloadAgent.java`, falling back automatically to isolated one-shot launches).
- `mc-test-resource-pack/script.py` — Launches vanilla Minecraft with a single resource pack ZIP and prints resource-pack load logs (also provides `--prepare-only` for one-time version/JDK setup).
- `mc-test-resource-pack/PackReloadAgent.java` — Zero-dependency JVM agent compiled once with the bundled Temurin JDK to hot-reload packs inside a running Minecraft client.
- `mc_versions.py` — Shared resource formats, release aliases, and CLI targets.
- `ogg_templates.py` — Pure-Python valid Ogg Vorbis templates and serial patching used by `generate_test_packs.py`.

## Usage

### 1. Generate test resource packs

```bash
python3 tools/generate_test_packs.py
```

Useful options:
- `--extra-random 10` — Synthesize 10 additional randomized valid packs on top of the 23 named packs.
- `--size-scale 2.0` — Scale up the large HD packs for heavier stress testing.
- `--filter overlay` — Generate only named packs matching a substring.
- `--list` — List available named pack recipes.

Packs and `manifest.json` are written to `tools/generated_packs/` by default (gitignored).

### 2. Obfuscate and test in Minecraft

```bash
python3 tools/test_packs_in_mc.py
```

Useful options:
- `--mc-versions 26.2` — Test only packs compatible with Minecraft `26.2` (avoids downloading multiple Minecraft versions).
- `--all-versions` — Test one client per supported format in the pack’s range. Use `--mc-versions` to request specific patch releases.
- `--profiles fast,rename,best-fast,obf-shaders,target` — Choose which PackOBF CLI option profiles to run.
- `--packobf-args "-c fast -r -b -C -S aggressive"` — Run custom `packobf_cli` flags.
- `--also-test-original` — Also launch Minecraft on the un-obfuscated pack as a baseline check.
- `--skip-minecraft` — Run PackOBF and ZIP Central Directory validation without launching Minecraft (useful in headless environments).
- `--fail-on-packobf-warnings` — Fail if PackOBF logs any warnings.
- `--build` — Build `packobf_cli` (`cargo build --release -p packobf_cli`) before running.
- `-v` / `--verbose` — Stream Minecraft logs live to stdout.

Per-case logs and `report.json` are written to `tools/test_runs/` (gitignored).


## Regression tests

Run `python3 -m unittest tools.test_pack_tools` from the repository root. These tests use the Python standard library and run without a Minecraft installation.
