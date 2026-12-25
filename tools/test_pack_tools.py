"""Regression tests for the development tools. No game installation or network needed."""
from __future__ import annotations

import contextlib
import hashlib
import io
import json
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

if __package__:
    from . import generate_test_packs as generator, test_packs_in_mc as runner
else:
    import generate_test_packs as generator
    import test_packs_in_mc as runner


class FixtureTests(unittest.TestCase):
    def test_legacy_shader_include_is_in_minecraft_namespace(self):
        for pack, prefix in [
            (generator._recipe_03_legacy_1_21_1_overrides(42), ""),
            (generator._recipe_14_overlays_legacy_range(42), "ov_1_21_1/"),
            (generator.generate_random_pack(14, 42), ""),
        ]:
            with self.subTest(pack=pack.name):
                root = prefix + "assets/minecraft/shaders/"
                self.assertIn(root + "include/color_math.glsl", pack.files)
                self.assertIn(b"#moj_import <color_math.glsl>", pack.files[root + "core/rendertype_gui.fsh"])

    def test_26_3_shader_and_minor_format(self):
        path = "assets/minecraft/shaders/core/gui.fsh"
        for pack, prefix in [
            (generator._recipe_13_shade_override_26_3(42), ""),
            (generator._recipe_22_large_multi_version_26_1_to_26_3(42, 0.1), "ov_26_3_shade/"),
            (generator.generate_random_pack(4, 42), "ov_spirv/"),
        ]:
            with self.subTest(pack=pack.name):
                meta = json.loads(pack.files["pack.mcmeta"])
                self.assertEqual(meta["pack"]["max_format"], [97, 1])
                if prefix:
                    self.assertIn(b"#moj_import", pack.files[path])
                    overlays = {e["directory"]: e for e in meta["overlays"]["entries"]}
                    self.assertEqual(overlays[prefix.rstrip("/")]["max_format"], [97, 1])
                shader = pack.files[prefix + path]
                self.assertIn(b"#include <minecraft:dynamictransforms.glsl>", shader)
                self.assertNotIn(b"#moj_import", shader)
                self.assertIn(b"layout(location = 0) in", shader)
                self.assertIn(b"layout(location = 0) out", shader)

    def test_26_4_recipe_and_patch_alias(self):
        pack = generator._recipe_23_features_26_4(42)
        meta = json.loads(pack.files["pack.mcmeta"])
        self.assertEqual(meta["pack"]["min_format"], [104, 0])
        self.assertEqual(meta["pack"]["max_format"], [104, 0])
        self.assertEqual(pack.mc_versions, ["26.4.1"])
        shader = pack.files["assets/minecraft/shaders/core/gui.fsh"]
        self.assertIn(b"#include <minecraft:dynamictransforms.glsl>", shader)
        self.assertNotIn(b"#moj_import", shader)
        self.assertIn("assets/minecraft/models/block/polished_calcite.json", pack.files)
        self.assertIn("assets/minecraft/sounds/block/blue_ice/break1.ogg", pack.files)

    def test_multi_version_coverage_matches_zip_metadata(self):
        with tempfile.TemporaryDirectory() as tmp:
            for pack, expected_count in [
                (generator._recipe_14_overlays_legacy_range(42), 6),
                (generator._recipe_16_overlays_cross_boundary(42), 8),
            ]:
                path = Path(tmp) / "pack.zip"
                pack.write_zip(path)
                self.assertEqual(len(pack.mc_versions), expected_count)
                self.assertEqual(pack.mc_versions, runner.detect_versions_from_zip(path))

    def test_overlays_use_single_directory_names(self):
        for pack in (generator._recipe_15_overlays_modern_stacked(42), generator.generate_random_pack(9, 42)):
            for entry in json.loads(pack.files["pack.mcmeta"])["overlays"]["entries"]:
                directory = entry["directory"]
                self.assertNotIn("/", directory)
                self.assertTrue(any(name.startswith(directory + "/assets/") for name in pack.files))

    def test_combined_atlas_contains_item_sources(self):
        files = generator._recipe_08_atlases_all_sources_1_21_8(42).files
        sources = json.loads(files["assets/minecraft/atlases/blocks.json"])["sources"]
        self.assertIn({"type": "directory", "source": "custom_items", "prefix": "citem/"}, sources)
        self.assertIn({"type": "single", "resource": "atlasdemo:raw/direct_icon"}, sources)
        self.assertNotIn("assets/minecraft/atlases/items.json", files)

    def test_animation_references_every_frame(self):
        pack = generator._recipe_01_tiny_minimal_26_2(42)
        for count in (2, 4, 6):
            pack.add_block_cube("test", "animated", animated_frames=count)
            meta = json.loads(pack.files["assets/test/textures/block/animated.png.mcmeta"])
            frames = meta["animation"]["frames"]
            self.assertEqual([*range(count - 1), {"index": count - 1, "time": 6}], frames)

    def test_random_overlay_keeps_base_animation_dimensions(self):
        for index in (3, 9):
            pack = generator.generate_random_pack(index, 42)
            directory = json.loads(pack.files["pack.mcmeta"])["overlays"]["entries"][0]["directory"]
            path = f"assets/rnd{index:02d}/textures/block/b_00.png"
            self.assertIn(path + ".mcmeta", pack.files)
            width, height = struct.unpack_from(">II", pack.files[f"{directory}/{path}"], 16)
            self.assertEqual(height, width * 4)


class RunnerTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.work = self.root / "work"
        self.pack = self.root / "pack.zip"
        generator._recipe_01_tiny_minimal_26_2(42).write_zip(self.pack)

    def run_suite(self, *args):
        argv = ["test_packs_in_mc.py", "--packobf-bin", sys.executable, "--work-dir", str(self.work),
                "--profiles", "fast", *map(str, args)]
        # Copying the input produces an independently verifiable ZIP without a Rust build.
        def copy_pack(binary, source, output, extra_args, **kwargs):
            shutil.copyfile(source, output)
            return 0, "", 0.0, [], []

        with patch.object(sys, "argv", argv), patch.object(runner, "run_packobf", side_effect=copy_pack), \
                contextlib.redirect_stdout(io.StringIO()):
            code = runner._run_main(threading.Event())
        return code, json.loads((self.work / "report.json").read_text())

    def test_identical_stems_keep_separate_outputs_and_logs(self):
        other = self.root / "other" / "pack.zip"
        generator._recipe_01_tiny_minimal_26_2(77).write_zip(other)
        code, report = self.run_suite("--skip-minecraft", "--keep-outputs", self.pack, other)
        self.assertEqual(code, 0)
        self.assertEqual(report["passed"], 2)
        self.assertEqual(len({case["log_file"] for case in report["results"]}), 2)
        self.assertEqual({p.read_bytes() for p in (self.work / "obfuscated").glob("*.zip")},
                         {self.pack.read_bytes(), other.read_bytes()})

    def test_patch_alias_selects_matching_format_only(self):
        pack = runner.PackInfo("legacy", self.pack, ["1.21.3"], "1.21.3")
        self.assertTrue(pack.supports("1.21.2"))
        self.assertFalse(pack.supports("1.21.7"))
        self.assertFalse(pack.supports("unknown"))
        self.assertEqual(runner.resolve_profile_args("target", "1.21.2", [])[-1], "v1-21-2")

        pack_26_4 = runner.PackInfo("v264", self.pack, ["26.4.1"], "26.4.1")
        self.assertTrue(pack_26_4.supports("26.4"))
        self.assertTrue(pack_26_4.supports("26.4.1"))
        self.assertFalse(pack_26_4.supports("26.3"))
        self.assertEqual(runner.resolve_profile_args("target", "26.4", [])[-1], "v26-4")
        self.assertEqual(runner.resolve_profile_args("target", "26.4.1", [])[-1], "v26-4")

    def test_preset_does_not_conflict_with_auto_threads(self):
        for flags in (["-p", "best"], ["-p", "ultra"], ["--preset=normal"], ["-pfast"], ["--num-threads=3"], ["-n4"], ["-c", "fast"]):
            with self.subTest(flags=flags), patch.object(runner.subprocess, "run") as run:
                run.return_value = subprocess.CompletedProcess([], 0, "")
                runner.run_packobf(Path("cli"), self.pack, self.work / "out.zip", flags, num_threads=2)
                self.assertEqual("-n" in run.call_args.args[0], flags == ["-c", "fast"])

    def test_streaming_hash_matches_original_bytes(self):
        data = b"abc" * 500_000
        self.pack.write_bytes(data)
        self.assertEqual(runner.sha256_file(self.pack), hashlib.sha256(data).hexdigest())

    def test_atlas_errors_fail_without_strict_warnings(self):
        for message in (
            "Missing sprite: test:textures/sheet.png",
            "Unable to find texture realms:textures/key.png",
            "Invalid frame index on sprite rnd09:block/b_00 frame 3: 3",
        ):
            output = f"Reloading ResourceManager: vanilla, file/pack.zip\n[Worker/WARN]: {message}"
            ok, issues = runner.analyze_minecraft_output(0, output)
            self.assertFalse(ok)
            self.assertIn(message, issues[0])

    def test_offline_account_errors_do_not_fail_a_pack(self):
        output = (
            "Reloading ResourceManager: vanilla, file/pack.zip\n"
            "[Download-2/ERROR]: Failed to fetch Realms feature flags\n"
            "[Download-2/ERROR]: Failed to fetch user properties\n"
            "[IO-Worker-1/ERROR]: Couldn't connect to realms\n"
            "[Render thread/INFO]: Created: 1024x512x4 minecraft:textures/atlas/blocks.png-atlas"
        )
        self.assertEqual(runner.analyze_minecraft_output(0, output), (True, []))

    def test_stalled_one_shot_cannot_pass_on_log_silence(self):
        proc = Mock(stdout=io.BytesIO(b"Reloading ResourceManager: vanilla, file/pack.zip\n"))
        proc.poll.return_value = None
        prep = Mock(base_command=["java"])
        with patch.object(runner.subprocess, "Popen", return_value=proc), \
                patch.object(runner, "register_process"), patch.object(runner, "terminate_process"), \
                patch.object(runner, "time") as clock:
            clock.monotonic.side_effect = [0, 0, 0, 3, 6, 6]
            result = runner.run_oneshot_isolated_mc(prep, self.pack, self.work, timeout=5)
        self.assertFalse(result.ok)
        self.assertEqual(result.returncode, 124)

    def test_agent_preparation_failure_preserves_oneshot_command(self):
        metadata = {k: k for k in ("mc_root", "java", "javac", "jar", "version_json")}
        metadata["base_command"] = ["java", "Main"]
        output = "@@PREPARE_JSON@@" + json.dumps(metadata)
        for failing_step in ("compile", "mappings"):
            with self.subTest(step=failing_step), \
                    patch.object(runner.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, output)), \
                    patch.object(runner, "ensure_agent_jar", return_value=Path("agent.jar")) as compile_jar, \
                    patch.object(runner, "resolve_reload_symbols") as mappings, patch.object(runner, "safe_print"):
                if failing_step == "compile":
                    compile_jar.side_effect = RuntimeError("javac failed")
                else:
                    mappings.side_effect = OSError("offline")
                prep = runner.prepare_minecraft_version(Path("script.py"), "1.21.8")
                self.assertIsNone(prep.agent_jar)
                self.assertEqual(prep.base_command, metadata["base_command"])

    def test_stop_on_fail_skips_queued_custom_testers(self):
        failure = runner.McOutcome(False, 1, 0.0, "", ["failed"])
        with patch.object(runner, "run_custom_mc_tester", return_value=failure) as tester:
            code, report = self.run_suite("--mc-tester", __file__, "--mc-jobs", "1", "--stop-on-fail",
                                          "--also-test-original", self.pack)
        self.assertEqual(code, 1)
        self.assertEqual(report["failed"], 1)
        tester.assert_called_once()


if __name__ == "__main__":
    unittest.main()
