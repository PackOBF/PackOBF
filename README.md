# PackOBF,

### an open-source Minecraft: Java Edition resource pack minimizer written in Rust.

PackOBF is a resource pack minimizer and checker for Minecraft: Java Edition.
PackOBF is able to reduce the size of a resource pack and detect issues with PNG/OGG/JSON files.
By parsing these files like Minecraft would do, it can detect issues like missing required fields,
wrong value types in JSON files and malformed PNG/OGG files.

## Usage

### CLI

PackOBF comes with a command-line interface, here is how to use it:

```
Usage: packobf_cli [OPTIONS] --input-file <FILE> --output-file <FILE>

Options:
  -i, --input-file <FILE>                        
  -o, --output-file <FILE>                       
  -p, --preset <PRESET>                          [possible values: fast, normal, best]
  -l, --log-level <LOG_LEVEL>                    [default: info] [possible values: info, warning, error, none]
      --cache-file <CACHE_FILE>                  
  -c, --compression <COMPRESSION>                [default: normal] [possible values: fast, normal]
  -S, --shader-compression <SHADER_COMPRESSION>  [default: none] [possible values: none, minify, conservative, balanced, aggressive]
  -s, --sound-quality <SOUND_QUALITY>            [default: dynamic] [possible values: dynamic, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
  -r, --rename-files                             
  -b, --block-unzipping                          
  -C, --corrupt-png-files                        
  -n, --num-threads <NUM_THREADS>                
  -t, --target-version <TARGET_VERSION>          [possible values: v1-21-1, v1-21-2, v1-21-4, v1-21-5, v1-21-6, v1-21-7, v1-21-9, v1-21-11, v26-1, v26-2, v26-3]
  -h, --help                                     Print help (see more with '--help')
  -V, --version                                  Print version
```

> [!TIP]
> Using `--preset` is a good choice when trying PackOBF for the first time, possible values are: `fast`, `normal`, and
`best`.

### Web

Alternatively, you can use PackOBF in your browser at https://packobf.misieur.me/ however, it will be slower and miss some features compared to the native app
because of internet browser restrictions.

> [!NOTE]
> See [OPTIONS](/docs/usage/OPTIONS.md) for more information about each option.

## List of features

### JSON Files

PackOBF parses JSON files in memory and knows for JSON files in `items`, `models`, `blockstates`, `fonts`,
`sound_definitions`, and `atlas` folders
which fields exist, which ones are required, their type (string, integer, etc.) and their default value.
With all of this data, PackOBF removes fields that are unknown by Minecraft, values that are
already the default one, spaces and line breaks.
> [!NOTE]
> For any other JSON file, PackOBF only simplifies them, removes spaces, newlines, etc.

### PNG Files

PackOBF uses [an oxipng fork](https://github.com/PackOBF/oxipng) to losslessly minimize PNG files.  
Moreover, if you enable the *Corrupt PNG Files* option (`--corrupt-png-files`), your PNG images will be
corrupted and unreadable for lots of image software except for Minecraft, and they will have some bytes removed.

### Resource pack file

PackOBF has its own way of writing ZIP files, which will break popular ZIP file extractors but works with Minecraft.
This way of writing ZIP files is not conventional, but it allows saving file size when duplicated files are in the
resource pack and does not write useless data like folders and other fields on the ZIP file.
PackOBF by itself breaks some ZIP file software, however, the `jar -xf output.zip` command from Java will still be able
to unzip it.
By enabling the *Block resource pack unzipping* option (`--block-unzipping`), it will totally block JAR and lots
of software (including JD-GUI, Minecraft mods) from unzipping your resource pack while Minecraft can still load it.

### Renaming files

PackOBF is able to rename resource pack overlays, models, textures and sounds that don't override Minecraft files to
smaller names (example: `assets/_/textures/i/a.png` instead of `assets/minecraft/textures/item/my_cool_item.png`) while
keeping everything working.

### Shaders

PackOBF minifies and obfuscates core and post shaders with [mcglsl](https://github.com/PackOBF/MC-GLSL). Enable it
with `--shader-compression [none, minify, conservative, balanced, aggressive]`. `minify`
removes characters without changing the shader structure. The other values are mcglsl's obfuscation profiles. They
rename symbols and apply proven size-reducing rewrites, from `conservative` (private symbols only) to `aggressive`.
Shaders are treated as overrides of vanilla: files that vanilla shaders import, and shaders whose rewrite cannot be
proven safe by MC-GLSL, keep their original bytes. With `--target-version`, shaders are processed for that version. Without it,
a shader is rewritten only when every supported version give the same result. Shaders in overlays are
processed per version, using the files each version actually loads.

## License

PackOBF is open-source software (OSS) distributed under the MIT license. See [`LICENSE.md`](LICENSE.md) for complete license.

> [!NOTE]
> No code from any other project has been "stolen" or used as inspiration, all researches were made using public server resource packs and online resources such as [ImHex](https://github.com/werwolv/imhex).

## How to use the library (for developers)

See [How to use the library (for developers)](docs/usage/HOW_TO_USE_LIBRARY_DEVS.md)


## Building from source
Install the Rust toolchain (see https://rustup.rs/).

### CLI
```shell
cargo build -r -p packobf_cli
```

### GUI
See the [desktop build instructions](packobf_gui/README.md) for Linux, macOS, and Windows.


## AI usage

Most of the code in the packobf rust crate was written by hand, however some optional parts of packobf were written using LLMs: the GUI, the MC-GLSL library used to minify/parse/validate/obfuscate Minecraft shaders, and development tools that are never published (mcdoc2rust, mc-test-resource-pack). If you don't want to use code that could be considered as "AI Slop", use the CLI version without the `shader_compression` option.