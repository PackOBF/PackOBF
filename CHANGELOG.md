# Changelog

## [1.0.0-beta.2](https://github.com/PackOBF/PackOBF/compare/v1.0.0-beta.1...v1.0.0-beta.2) (2026-12-12)


### Features

* **cli:** use the ellipsis symbole for progress ([13b4f0f](https://github.com/PackOBF/PackOBF/commit/13b4f0f2f651e92752f03aeb6bd277344f0cf743))
* **java:** Add Java 8 compatibility ([2094e63](https://github.com/PackOBF/PackOBF/commit/2094e639010a372f8065659d1378c00339bd0393))


### Bug Fixes

* **packobf:** remove debug log for JSON files ([79bac26](https://github.com/PackOBF/PackOBF/commit/79bac26d5079989df26284bc8aa2be97fe7f51c8))
* **release-please:** fix versioning strategy ([e76da63](https://github.com/PackOBF/PackOBF/commit/e76da63b073f76a9095072599a1ddbc9597751fd))

## [1.0.0-beta.1](https://github.com/PackOBF/PackOBF/compare/v1.0.0-beta.1...v1.0.0-beta.1) (2026-12-06)


### What’s new

- **Native desktop apps.** The desktop interface now uses GTK 4 and libadwaita on Linux, SwiftUI on macOS, and WinUI 3 on Windows.
- **Browser support.** WebAssembly bindings let PackOBF optimize resource packs in the browser. [Try PackOBF on the web](https://packobf.misieur.me/)
- **Resource pack validation.** PackOBF now uses mcdoc schemas to parse and validate Minecraft assets, with updated built-in resource data for Minecraft 26.3.
- **Shader optimization.** MC-GLSL adds version-aware minification and obfuscation for core and post shaders, including shaders in overlays. PackOBF preserves the original shader when it can’t verify that a rewrite is safe. [Shader options](https://github.com/PackOBF/PackOBF/blob/main/docs/usage/OPTIONS.md#shader-compression-shader_compression)
- **Configurable Ogg quality.** Use `--sound-quality` to choose a fixed quality level or keep the default `dynamic` mode, which selects quality based on sound duration.

### Fixes

- Fixed broken texture references for atlas sprites whose names differ from the source texture, including `#` references in models.
- Fixed texture and sound renaming edge cases and false unused-model warnings.
