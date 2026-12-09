# PackOBF Options

<!-- TOC -->
* [PackOBF Options](#packobf-options)
  * [Compression Level (`compression`)](#compression-level-compression)
  * [Shader Compression (`shader_compression`)](#shader-compression-shader_compression)
  * [Sound Quality (`sound_quality`)](#sound-quality-sound_quality)
  * [Rename files (`rename_files`)](#rename-files-rename_files)
  * [Block unzipping (`block_unzipping`)](#block-unzipping-block_unzipping)
  * [Corrupt PNG images (`corrupt_png_files`)](#corrupt-png-images-corrupt_png_files)
  * [Target version (`target_version`)](#target-version-target_version)
  * [Advanced options](#advanced-options)
    * [Num Thread (`num_threads`)](#num-thread-num_threads)
<!-- TOC -->

## Compression Level (`compression`)

Used for any file in the resource pack and PNG images before being compressed in the resource pack.

| Compression level | Description                                      |
|-------------------|--------------------------------------------------|
| Fast              | Uses libdeflate level 6 and fast oxipng options  |
| Normal            | Uses libdeflate level 12 and slow oxipng options |

> [!NOTE]
> You may not want to use the Ultra compression level if it's not for testing/benchmarking
> as it will take a long time to compress for a result close to Best.

## Shader Compression (`shader_compression`)

The values match mcglsl's modes: lossless minification, or obfuscation with one of its profiles.

| Shader compression | Value | Description                                                                                          |
|--------------------|-------|------------------------------------------------------------------------------------------------------|
| None               | 0     | No compression                                                                                       |
| Minify             | 1     | Prints the shader without unnecessary characters; the shader structure is unchanged                  |
| Conservative       | 2     | Minify, and renames private symbols (locals, parameters, and globals that no shared include uses)|
| Balanced           | 3     | Conservative, plus coordinated renaming across includes and proven size-reducing rewrites |
| Aggressive         | 4     | Balanced, plus further proven size-reducing structural rewrites                                      |

Shaders are processed as overrides of vanilla shaders, using the vanilla shader metadata that mcglsl embeds for every
supported version. Shared includes, files imported by vanilla shaders, and shaders whose rewrite cannot be proven safe
are kept unchanged; the log says why. With `target_version`, shaders are processed for that version. Without it, a
shader is rewritten only when all versions from 1.21.1 to 26.3 produce the same output.

Shaders in overlays are supported. For each version, PackOBF processes the shaders that version actually loads: the
base files plus the overlays active for it, in priority order. A file is rewritten only if every version that loads it
produces the same text. For example, a base shader using `#moj_import` and a 26.3 overlay using `#include` are both
processed. Overlays whose format range extends past the supported versions are only checked for supported versions,
and the log says so. Files in directories that `pack.mcmeta` does not declare as overlays are kept unchanged. If
`pack.mcmeta` has a `filter` block, shaders with imports are kept unchanged, because the filter can hide the vanilla
files they import.

## Sound Quality (`sound_quality`)

Re-encodes `.ogg` sound files to mono using `libvorbis` in quality-based VBR mode at the requested quality level. If a
sound cannot be decoded or encoded, a warning is logged and the original file is kept unchanged. See more about vorbis quality at https://en.wikipedia.org/wiki/Vorbis#Technical_details.

| Sound quality | Description                                                                            |
|---------------|----------------------------------------------------------------------------------------|
| Dynamic       | Default. Chooses a quality level automatically based on the sound's duration           |
| `-1` to `10`  | Fixed `libvorbis` VBR quality level (`-1` is the lowest quality, `10` is the highest)  |

When `Dynamic` is selected, the quality level is chosen from the sound duration:

| Duration           | Quality |
|--------------------|---------|
| `< 2 s`            | `1` (~80 kbit/s)     |
| `2 s` – `< 10 s`   | `2` (~96 kbit/s)    |
| `10 s` – `< 120 s` | `3` (~112 kbit/s)    |
| `>= 120 s`         | `4` (~128 kbit/s)    |

## Rename files (`rename_files`)

Renames resource pack overlays, models, textures, and sounds to small names, with the most referenced files
having smaller names than the least referenced files. PackOBF creates mappings internally to rename
references in other files (e.g., textures in models).

> [!NOTE]
> PackOBF knows which files are vanilla files (e.g., assets/textures/item/apple.png) for all the versions supported by the
> PackOBF version that you are using, if you want to support newer versions, keep in mind to update PackOBF.

## Block unzipping (`block_unzipping`)

Adds additional information to the resource pack file to break tools wanting to write its files onto a file system.

## Corrupt PNG images (`corrupt_png_files`)

Replaces some parts of PNG images that Minecraft's image reader does not care about, but that would make common image
software think the image is broken.

> [!NOTE]
> This option actually allows removing four bytes from each PNG image, which will make your resource pack smaller.

## Target version (`target_version`)

If defined, removes files from overlays that are meant for other Minecraft versions, remove fields in JSON files that
do not exist on the chosen Minecraft version and the `items` folder for versions before 1.21.4.

---

## Advanced options

### Num Thread (`num_threads`)

The number of threads that PackOBF will use for concurrent tasks.