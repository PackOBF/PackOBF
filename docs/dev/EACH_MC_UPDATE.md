# What to do each Minecraft update
- Update [`/packobf/src/version.rs`](/packobf/src/version.rs)
- Update Minecraft versions in the [Linux](/packobf_gui/platforms/linux/options.rs), [macOS](/packobf_gui/platforms/macos/Sources/PackView.swift), and [Windows](/packobf_gui/platforms/windows/MainWindow.xaml.cs) GUI options
- Update [`me.misieur.packobf.options.MinecraftVersion`](/java/src/main/java/me/misieur/packobf/options/MinecraftVersion.java) version enum
- Update the testing tools in [`/tools/`](/tools/):
  - Add the release, resource format major and minor, PackOBF target, and any patch aliases to `VERSIONS` in [`/tools/mc_versions.py`](/tools/mc_versions.py).
  - Update `make_gui_fsh` and multi-version shader overlays in [`/tools/generate_test_packs.py`](/tools/generate_test_packs.py) if the shader interface changed. Cover new features in `NAMED_RECIPES`.
  - Update `DEFAULT_VERSION` in [`/tools/mc-test-resource-pack/script.py`](/tools/mc-test-resource-pack/script.py) (and fallback version in [`/tools/test_packs_in_mc.py`](/tools/test_packs_in_mc.py) if needed)
  - Run `python3 tools/generate_test_packs.py --clean` and `python3 tools/test_packs_in_mc.py --also-test-original --mc-versions <new_version>` to verify the new version end-to-end
- Update [`README.md`](/README.md)
