<div align="center">
  <a href="https://packobf.misieur.me/">
    <img width="720" src="assets/banner.svg" alt="PackOBF">
  </a>

  <p>An open-source Minecraft: Java Edition resource pack minimizer and checker written in Rust.</p>

  <p>
    <a href="https://github.com/PackOBF/PackOBF/releases/tag/v1.0.0-beta.2"><!-- x-release-please-version --><img
        src="https://img.shields.io/github/v/release/PackOBF/PackOBF?include_prereleases&style=flat&color=3189ff&labelColor=1e293b"
        alt="Latest release"
    ></a>
    <a href="#library-usage"><img
        src="https://img.shields.io/maven-central/v/me.misieur/packobf?style=flat&color=3189ff&labelColor=1e293b&logo=openjdk&logoColor=white"
        alt="Maven Central"
    ></a>
    <a href="#compatibility"><img
        src="https://img.shields.io/badge/Minecraft-1.21.1%20--%2026.4.1-3189ff?style=flat&labelColor=1e293b"
        alt="Minecraft 1.21.1 to 26.4.1"
    ></a>
    <a href="https://github.com/PackOBF/PackOBF/actions/workflows/build.yml"><img
        src="https://img.shields.io/github/actions/workflow/status/PackOBF/PackOBF/build.yml?branch=main&style=flat&color=3189ff&labelColor=1e293b&logo=githubactions&logoColor=white"
        alt="Build status"
    ></a>
    <a href="LICENSE.md"><img
        src="https://img.shields.io/github/license/PackOBF/PackOBF?style=flat&color=3189ff&labelColor=1e293b"
        alt="MIT License"
    ></a>
  </p>

  <p>
    <a href="https://github.com/PackOBF/PackOBF/releases/tag/v1.0.0-beta.2"><!-- x-release-please-version --><img align="middle" height="56" src="assets/btn-releases.svg" alt="Releases"></a>
    <a href="https://packobf.misieur.me/#web-app"><img align="middle" height="48" src="assets/btn-web.svg" alt="Web App"></a>
  </p>

  <sub>
    <a href="#features">Features</a> |
    <a href="#pipeline">Pipeline</a> |
    <a href="#usage">Usage</a> |
    <a href="#compatibility">Compatibility</a> |
    <a href="#library-usage">Library usage</a> |
    <a href="#building-from-source">Building from source</a>
  </sub>
</div>

<br>
PackOBF parses resource pack files the same way Minecraft does to reduce archive size and report issues in JSON, PNG,
and OGG files, such as missing required fields, wrong JSON value types, unresolved or unused asset references, and
malformed media.

## Features

| Area           | What PackOBF does                                                                                                                                                                                                                                             |
|----------------|---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| JSON files     | Parses `items`, `models`, `blockstates`, `fonts`, `equipment`, `sound_definitions`, and `atlases` using Minecraft's schema; strips unknown fields, default values, and whitespace (all other JSON files are minified). Optional `--keep-unknown-fields` preserves custom/modded fields, and `--raw-json` skips typed parsing to only minify JSON files. |
| PNG textures   | Losslessly optimizes PNGs with [PackOBF/oxipng](https://github.com/PackOBF/oxipng). Optional `--corrupt-png-files` removes four extra bytes per PNG so most image editors reject them while Minecraft still loads them.                                       |
| OGG sounds     | Re-encodes `.ogg` audio to mono using `libvorbis` VBR, either with duration-based `dynamic` quality or a fixed quality from `-1` to `10`. Unreadable sounds are logged and kept as-is. Use `original` to skimp this.                                                                       |
| Shaders        | Minifies and obfuscates core and post shaders with [MC-GLSL](https://github.com/PackOBF/MC-GLSL) (`minify`, `conservative`, `balanced`, `aggressive`).                                                                                                        |
| File renaming  | Shortens non-vanilla overlays, models, textures, and sounds (for example `assets/_/textures/i/a.png` instead of `assets/minecraft/textures/item/my_cool_item.png`) and rewrites all references, assigning shorter names to more frequently referenced assets. |
| ZIP archive    | Custom ZIP writer deduplicates identical file payloads and omits directory entries and unused header fields. Optional `--block-unzipping` blocks `jar`, JD-GUI, and extraction mods while keeping Minecraft compatibility.                                    |
| Target version | Optional `--target-version` strips overlays for other versions, removes JSON fields absent on that version, and drops `items/` before `1.21.4`.                                                                                                               |

### Shaders

`--shader-compression` accepts `none`, `minify`, `conservative`, `balanced`, and `aggressive`. `minify` removes
unnecessary characters without altering structure; the remaining values map to MC-GLSL's obfuscation profiles, renaming
symbols and applying proven size-reducing rewrites from `conservative` (private symbols only) to `aggressive`. Shaders
are treated as vanilla overrides: files imported by vanilla shaders and shaders whose rewrite cannot be proven safe keep
their original bytes. With `--target-version`, shaders are processed for that version; without it, a shader is rewritten
only when every supported version produces the same output. Overlay shaders are processed per version using the files
each version actually loads.

### ZIP extraction behavior

PackOBF's ZIP layout breaks standard unzip tools by default, though Java's `jar -xf output.zip` can still extract the
archive. Enabling `--block-unzipping` adds a null-byte entry (`\0`) that prevents `jar`, JD-GUI, and Minecraft mods from
extracting the pack while Minecraft continues to load it.

## Pipeline

```mermaid
flowchart LR
    A[Input ZIP] --> B[Read Entries & Resolve Overlays]
    B --> C[Parse Typed Assets & Count References]
    C --> D[Usage Checker]
    C --> E[Identifier Renamer]
    E --> F[Optimize JSON, PNG, OGG & Shaders]
    F --> G[OptimizedZipWriter & Cache]
    G --> H[Output ZIP]
```

## Usage

### CLI

Download a prebuilt binary from
GitHub [Releases](https://github.com/PackOBF/PackOBF/releases/latest), [Actions](https://github.com/PackOBF/PackOBF/actions/workflows/build.yml)
or build it from source, then run:

```shell
packobf_cli -i input.zip -o output.zip
```

> [!TIP]
> Using `--preset` (`fast`, `normal`, `best`, or `ultra`) is a good starting point when trying PackOBF for the first time.

See [docs/usage/OPTIONS.md](docs/usage/OPTIONS.md) for detailed explanations of every option.

<details>
<summary>Full CLI reference (packobf_cli --help)</summary>

```text
Usage: packobf_cli [OPTIONS] --input-file <FILE> --output-file <FILE>

Options:
  -i, --input-file <FILE>
  -o, --output-file <FILE>
  -p, --preset <PRESET>                          [possible values: fast, normal, best, ultra]
  -l, --log-level <LOG_LEVEL>                    [default: info] [possible values: info, warning, error, none]
      --cache-file <CACHE_FILE>
  -c, --compression <COMPRESSION>                [default: normal] [possible values: fast, normal, best, ultra]
  -S, --shader-compression <SHADER_COMPRESSION>  [default: none] [possible values: none, minify, conservative, balanced, aggressive]
  -s, --sound-quality <SOUND_QUALITY>            [default: dynamic] [possible values: original, dynamic, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
  -r, --rename-files
  -b, --block-unzipping
  -C, --corrupt-png-files
  -n, --num-threads <NUM_THREADS>
  -t, --target-version <TARGET_VERSION>          [possible values: v1-21-1, v1-21-2, v1-21-4, v1-21-5, v1-21-6, v1-21-7, v1-21-9, v1-21-11, v26-1, v26-2, v26-3, v26-4]
  -R, --raw-json
  -k, --keep-unknown-fields
  -h, --help                                     Print help (see more with '--help')
  -V, --version                                  Print version
```

</details>

### Desktop GUI

Native desktop apps for Linux (GTK 4 / libadwaita), macOS (SwiftUI), and Windows (WinUI 3) are published
on [GitHub Releases](https://github.com/PackOBF/PackOBF/releases/latest).
See [packobf_gui/README.md](packobf_gui/README.md) for requirements and build steps.

### Web app

You can also run PackOBF directly in your browser at [packobf.misieur.me](https://packobf.misieur.me/#web-app). Due to browser
limitations, the web build is slower and omits some features compared to the native app.

## Compatibility

| Target                  | Supported                                                                                               |
|-------------------------|---------------------------------------------------------------------------------------------------------|
| Minecraft: Java Edition | `1.21.1`, `1.21.2`, `1.21.4`, `1.21.5`, `1.21.6`, `1.21.7`, `1.21.9`, `1.21.11`, `26.1`, `26.2`, `26.3`, `26.4.1` |
| CLI binaries            | Linux (`x86_64` GNU/musl, `aarch64`), macOS (`x86_64`, `aarch64`), Windows (`x86_64`, `aarch64`)        |
| Desktop GUI             | Linux (`x86_64`, GTK 4.10+, `libadwaita` 1.5+), macOS 15+ (`x86_64`, `aarch64`), Windows 10 1809+ (`x86_64`)                          |
| Java library            | Java 8+ with native JNI libraries for Linux, macOS, and Windows (`x86_64` and `aarch64`)                |

## Library usage

### Java (Maven Central)

Add the dependency in Gradle (`build.gradle.kts`):

```kotlin
repositories {
    mavenCentral()
}

dependencies {
    compileOnly("me.misieur:packobf:1.0.0-beta.2")
}
```

See [docs/usage/HOW_TO_USE_LIBRARY_DEVS.md](docs/usage/HOW_TO_USE_LIBRARY_DEVS.md) for a full Java example covering
`PackOBF.optimizeZip`, progress reporting, logging, and caching.

### Rust

The core pipeline lives in the `packobf` crate and exposes
`packobf::process_zip(input_bytes, &options, progress_tx, &log_tx, &cache_file)`.

## Building from source

Install the Rust toolchain from [rustup.rs](https://rustup.rs/).

| Crate                | Purpose                                                                |
|----------------------|------------------------------------------------------------------------|
| `packobf`            | Core library and resource pack optimization pipeline                   |
| `packobf_cli`        | Command-line interface                                                 |
| `packobf_gui`        | Native desktop frontends (Linux GTK 4, macOS SwiftUI, Windows WinUI 3) |
| `java` / `java/rust` | Java API and JNI native bridge                                         |
| `packobf_web`        | WebAssembly build for the browser app                                  |

Build the release CLI:

```shell
cargo build -r -p packobf_cli
```

For the desktop app, see [packobf_gui/README.md](packobf_gui/README.md).

## Notes

> [!NOTE]
> No code from any other project has been "stolen" or used as inspiration; all research was done using public server
> resource packs and online resources such as [ImHex](https://github.com/werwolv/imhex).

### AI usage

Most of the code in the `packobf` Rust crate was written by hand, however some optional parts of PackOBF were written
using LLMs: the GUI, the MC-GLSL library used to minify/parse/validate/obfuscate Minecraft shaders, the vanilla-mcdoc-rs library used to parse JSON assets, and development
tools that are never published (`tools/`). If you don't want to use code that could be
considered as "AI Slop", use the CLI version with the `raw_json` option and without `shader_compression`.

<div align="center">
<br>
<sub>
<a href="https://github.com/PackOBF/PackOBF/releases/latest">Releases</a> |
<a href="https://packobf.misieur.me/">Website</a> |
<a href="docs/usage/OPTIONS.md">Options Docs</a> |
<a href="docs/usage/HOW_TO_USE_LIBRARY_DEVS.md">Developer Guide</a> |
<a href="LICENSE.md">License</a>
</sub><br>
<sub>By PackOBF Team</sub>
</div>
