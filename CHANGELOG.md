# Changelog

## [1.0.0-beta.3](https://github.com/PackOBF/PackOBF/compare/v1.0.0-beta.2...v1.0.0-beta.3) (2026-12-25)


### ⚠ BREAKING CHANGES

* **java:** old code need to rename `dev.misieur` to `me.misieur`

### refractor

* **java:** rename `dev.misieur` to `me.misieur` ([5d6801d](https://github.com/PackOBF/PackOBF/commit/5d6801d5e29abc5f3f184bd2105eb1355c0dad8a))


### Features

* add original sound quality option ([994f6d6](https://github.com/PackOBF/PackOBF/commit/994f6d6999b76572382e686bc9c167e8e61cd5fd))
* do not generate atlas files when not needed ([07bcb0c](https://github.com/PackOBF/PackOBF/commit/07bcb0c307f7cae91ef836a415318ef36859c822))
* enable shader compression by default ([aba1380](https://github.com/PackOBF/PackOBF/commit/aba1380a0e3837f5cef4987e9ad8e1ad95a6094b))
* migrate asset JSON handling to vanilla_mcdoc_rs ([#21](https://github.com/PackOBF/PackOBF/issues/21)) ([6f2fe33](https://github.com/PackOBF/PackOBF/commit/6f2fe331e0a905baf5c4727f9833c654a96ed934))
* Minecraft 26.4 and 26.4.1 support ([77cbc79](https://github.com/PackOBF/PackOBF/commit/77cbc79a492c0e1f5e396785cf0c8a0d83c43af2))
* **packobf_web:** Add support for vorbis in web target ([#26](https://github.com/PackOBF/PackOBF/issues/26)) ([227e98c](https://github.com/PackOBF/PackOBF/commit/227e98c918cc18d1e8c28e437fac8fc70b776310))
* **packobf:** add zopfli compression options ([#25](https://github.com/PackOBF/PackOBF/issues/25)) ([27e80fe](https://github.com/PackOBF/PackOBF/commit/27e80fe40e457a0fb60fb8b11e98e7b361c836ce))
* **tools:** add automated resource pack testing suite ([623abc5](https://github.com/PackOBF/PackOBF/commit/623abc5db952d57f8d1851d4730571cfc1702c02))


### Bug Fixes

* **java:** Native class trying to load `rust.so` instead of `librust.so` on Linux ([321513c](https://github.com/PackOBF/PackOBF/commit/321513cee3ca7ecdad4b996e9db0fbe732a2136f))
* Missing textures and Unable to find texture errors ([526c3f5](https://github.com/PackOBF/PackOBF/commit/526c3f58e8d6756f9d41b3727e8b2ceffcc77838))
* not owned domains used in code ([ff2d048](https://github.com/PackOBF/PackOBF/commit/ff2d04816ceb20966dc71579da7532ea4cb877e3))
* not owned domains used in code ([a1f6438](https://github.com/PackOBF/PackOBF/commit/a1f643833e46074c30358eb9c3a673e5ab0976d5))
* **packobf:** fix resource pack parsing, renaming, and optimization issues ([a1d5330](https://github.com/PackOBF/PackOBF/commit/a1d5330719077b47908e596467118bfaa1eb0f01))
* **packobf:** Invalid path textures/.: Invalid segment '.' in path 'textures/.' ([6b2ec44](https://github.com/PackOBF/PackOBF/commit/6b2ec44fdafb0c237a155390c6c19bccd729f8ff))
* **packobf:** set log level of failed to optimize image log to error ([eb8eec3](https://github.com/PackOBF/PackOBF/commit/eb8eec3121cb45bbb8196cdffebebe7c024fe9c4))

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
