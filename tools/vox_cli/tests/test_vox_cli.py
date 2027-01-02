import json
import os
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import cleanup
from cleanup import auto_prune_target, cargo_locks, old_incremental_caches, superseded_incremental_caches, superseded_units
import commands
import content
import engine
import package
from commands import create_parser
from incremental import BuildState, BuildStep, parse_dependencies
from project import BuildError
from shaders import read_entry_points, shader_steps


class ShaderModuleTests(unittest.TestCase):
    def setUp(self) -> None:
        self.steps = {step.outputs[0].name: step.command for step in shader_steps("slangc", False)}

    def entries(self, module_name: str) -> list[str]:
        command = self.steps[module_name]
        return [command[index + 1] for index, argument in enumerate(command) if argument == "-entry"]

    def test_every_geometry_entry_has_its_own_module(self) -> None:
        for suffix in (".mesh.spv", ".vertex.spv"):
            modules = [name for name in self.steps if name.endswith(suffix)]
            self.assertTrue(modules)
            for name in modules:
                self.assertEqual(self.entries(name), [name.removesuffix(suffix)])

    def test_shared_module_leaves_mesh_entries_out(self) -> None:
        entries = self.entries("render.spv")
        self.assertIn("shade_voxel", entries)
        self.assertNotIn("build_brick_mesh", entries)

    def test_entry_points_are_read_with_their_stage(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "sample.slang"
            source.write_text(
                '[shader("mesh")]\n[numthreads(1, 1, 1)]\n[outputtopology("triangle")]\nvoid build() {}\n'
                '[shader("fragment")]\nfloat4 shade() : SV_Target { return 0; }\n',
                encoding="utf-8",
            )
            self.assertEqual(read_entry_points(source), [("mesh", "build"), ("fragment", "shade")])


class IncrementalTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary_directory.cleanup)
        self.root = Path(self.temporary_directory.name).resolve()
        self.source = self.write("source.slang", "a")
        self.library = self.write("library.slang", "b")
        self.output = self.write("output.spv", "c")
        self.dependency_file = self.write("output.d", f"output.spv: {self.source.name} {self.library.name}")
        self.state_path = self.root / "state.json"

    def write(self, name: str, content: str) -> Path:
        path = self.root / name
        path.write_text(content, encoding="utf-8")
        return path

    def recorded_state(self, step: BuildStep) -> BuildState:
        state = BuildState(self.root, self.state_path)
        state.record(step)
        state.save()
        return BuildState(self.root, self.state_path)

    def step(self, *arguments: str, inputs: tuple[Path, ...] | None = None) -> BuildStep:
        return BuildStep("step", ("tool", *arguments), (self.output,), inputs or (self.source, self.library))

    def test_unchanged_step_is_current(self) -> None:
        self.assertTrue(self.recorded_state(self.step()).is_current(self.step()))

    def test_new_modification_time_with_same_content_is_current(self) -> None:
        state = self.recorded_state(self.step())
        os.utime(self.source, (1, 1))
        self.assertTrue(state.is_current(self.step()))

    def test_changed_input_output_command_or_input_list_is_stale(self) -> None:
        extra = self.write("extra.slang", "e")
        self.assertFalse(self.recorded_state(self.step()).is_current(self.step("-O0")))
        self.assertFalse(
            self.recorded_state(self.step()).is_current(self.step(inputs=(self.source, self.library, extra)))
        )
        for path in (self.library, self.output):
            state = self.recorded_state(self.step())
            path.write_text("changed", encoding="utf-8")
            self.assertFalse(state.is_current(self.step()))
        state = self.recorded_state(self.step())
        self.output.unlink()
        self.assertFalse(state.is_current(self.step()))

    def test_imported_library_change_is_stale(self) -> None:
        dependencies = f"{self.root}/output.spv: {self.source} {self.library}".replace("\\", "\\\\").replace(
            ":\\", "\\:\\"
        ).replace(":/", "\\:/")
        self.dependency_file.write_text(dependencies, encoding="utf-8")
        step = BuildStep("shader", ("tool",), (self.output,), (self.source,), self.dependency_file)
        state = self.recorded_state(step)
        self.assertTrue(state.is_current(step))
        self.library.write_text("changed", encoding="utf-8")
        self.assertFalse(state.is_current(step))

    def test_corrupted_state_is_ignored(self) -> None:
        self.state_path.write_text("{", encoding="utf-8")
        self.assertFalse(BuildState(self.root, self.state_path).is_current(self.step()))

    def test_escaped_dependencies(self) -> None:
        content = "C\\:/out/a.spv: D\\:\\\\one\\\\a.slang D\\:\\\\with\\ space\\\\b.slang"
        self.assertEqual(parse_dependencies(content), (Path("D:\\one\\a.slang"), Path("D:\\with space\\b.slang")))
        posix_content = "/out/a.spv: /src/one/a.slang /src/with\\ space/b.slang"
        self.assertEqual(parse_dependencies(posix_content), (Path("/src/one/a.slang"), Path("/src/with space/b.slang")))


class CleanupTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary_directory.cleanup)
        self.root = Path(self.temporary_directory.name)

    def unit(
        self,
        package: str,
        name: str,
        kind: str,
        modified_at: int,
        features: str = "[]",
        path: int | None = None,
    ) -> Path:
        directory = self.root / package / name
        (directory / "fingerprint").mkdir(parents=True)
        fingerprint = directory / "fingerprint" / f"{kind}.json"
        payload = {"target": 1, "profile": 2, "features": features}
        if path is not None:
            payload["path"] = path
        fingerprint.write_text(json.dumps(payload), encoding="utf-8")
        os.utime(fingerprint, (modified_at, modified_at))
        return directory

    def test_only_older_equivalent_workspace_units_are_superseded(self) -> None:
        old = self.unit("vox-engine", "old", "lib-vox_engine", 100)
        self.unit("vox-engine", "new", "lib-vox_engine", 200)
        self.unit("vox-engine", "test", "test-lib-vox_engine", 100)
        self.unit("vox-engine", "tracy", "lib-vox_engine", 100, '["tracy"]')
        self.unit("serde", "one", "lib-serde", 100)
        self.unit("serde", "two", "lib-serde", 200)
        (self.root / "vox-engine" / "unfinished" / "out").mkdir(parents=True)
        self.assertEqual(superseded_units(self.root, {"vox-engine", "missing"}), [old])

    def test_all_packages_superseded_preserves_distinct_paths(self) -> None:
        old_serde = self.unit("serde", "one", "lib-serde", 100, path=10)
        self.unit("serde", "two", "lib-serde", 200, path=10)
        self.unit("read-fonts", "v37", "lib-read_fonts", 100, path=37)
        self.unit("read-fonts", "v41", "lib-read_fonts", 200, path=41)
        self.assertEqual(superseded_units(self.root), [old_serde])

    def test_superseded_incremental_caches_keeps_newest_per_crate(self) -> None:
        oldest = self.root / "vox_engine-aaa111"
        middle = self.root / "vox_engine-bbb222"
        newest = self.root / "vox_engine-ccc333"
        other = self.root / "vox_ui-ddd444"
        for directory, modified_at in ((oldest, 100), (middle, 200), (newest, 150), (other, 50)):
            directory.mkdir()
            os.utime(directory, (modified_at, modified_at))
        child = newest / "s-latest"
        child.mkdir()
        os.utime(child, (300, 300))
        self.assertEqual(superseded_incremental_caches(self.root, 2), [oldest])

    def test_auto_prune_target_removes_stale_and_respects_lock(self) -> None:
        profile = self.root / "debug"
        build_directory = profile / "build"
        incremental_directory = profile / "incremental"
        (profile / ".cargo-lock").parent.mkdir(parents=True, exist_ok=True)
        (profile / ".cargo-lock").write_bytes(b"")
        old_unit = build_directory / "serde" / "old"
        new_unit = build_directory / "serde" / "new"
        for unit, modified_at in ((old_unit, 100), (new_unit, 200)):
            (unit / "fingerprint").mkdir(parents=True)
            fp = unit / "fingerprint" / "lib-serde.json"
            fp.write_text(json.dumps({"path": 1, "target": 1, "profile": 2, "features": "[]"}), encoding="utf-8")
            os.utime(fp, (modified_at, modified_at))
        inc_old = incremental_directory / "vox_engine-aaa111"
        inc_new = incremental_directory / "vox_engine-bbb222"
        for directory, modified_at in ((inc_old, 100), (inc_new, 200)):
            directory.mkdir(parents=True)
            os.utime(directory, (modified_at, modified_at))
        with mock.patch.object(cleanup, "TARGET_DIRECTORY", self.root), mock.patch.object(cleanup, "report"):
            with cargo_locks([profile]):
                self.assertEqual(auto_prune_target(keep_incremental_per_crate=1), 0)
            self.assertTrue(old_unit.exists())
            auto_prune_target(keep_incremental_per_crate=1)
        self.assertFalse(old_unit.exists())
        self.assertTrue(new_unit.exists())
        self.assertFalse(inc_old.exists())
        self.assertTrue(inc_new.exists())

    def test_recent_incremental_cache_is_kept(self) -> None:
        old = self.root / "old"
        recent = self.root / "recent"
        old.mkdir()
        recent.mkdir()
        os.utime(old, (1, 1))
        self.assertEqual(old_incremental_caches(self.root, time.time() - 60), [old])

    def test_running_cargo_blocks_cleanup(self) -> None:
        (self.root / ".cargo-lock").write_bytes(b"")
        with cargo_locks([self.root]):
            with self.assertRaises(BuildError):
                with cargo_locks([self.root]):
                    self.fail("a trava deveria impedir a limpeza")


class CommandTests(unittest.TestCase):
    def test_extra_arguments_keep_their_order(self) -> None:
        cases = {
            ("test", "voxel_fluid", "--", "--nocapture"): ["voxel_fluid", "--", "--nocapture"],
            ("perf", "-OutputName", "base", "-DisableValidation"): ["-OutputName", "base", "-DisableValidation"],
            ("run", "--release", "--config", "a.ini"): ["--config", "a.ini"],
            ("launcher", "--release", "--shader-debug", "--smoke-test"): ["--smoke-test"],
            ("journal", "state", "debug/a", "--tick", "5", "--subject", "chunk/"): [
                "state", "debug/a", "--tick", "5", "--subject", "chunk/",
            ],
        }
        for arguments, expected in cases.items():
            self.assertEqual(create_parser().parse_known_args(arguments)[1], expected)


class LauncherTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary_directory.cleanup)
        root = Path(self.temporary_directory.name)
        self.bin_directory = root / "bin"
        self.build_directory = root / "target" / "release"
        self.bin_directory.mkdir()
        self.build_directory.mkdir(parents=True)
        for patcher in (
            mock.patch.object(engine, "BIN_DIRECTORY", self.bin_directory),
            mock.patch.object(engine, "TARGET_DIRECTORY", root / "target"),
            mock.patch.object(engine, "find_tool", return_value="cargo"),
            mock.patch.object(engine, "report"),
        ):
            patcher.start()
            self.addCleanup(patcher.stop)

    def test_builds_once_and_publishes_every_executable(self) -> None:
        names = ("vox", "vox-mod-studio", "vox-launcher")
        for name in names:
            (self.build_directory / f"{name}{engine.EXECUTABLE_SUFFIX}").write_text(name, encoding="utf-8")
        options = engine.EngineOptions(release=True, companions=names[1:])
        with mock.patch.object(engine, "run_checked") as run_checked:
            engine.build_engine(options)
        run_checked.assert_called_once_with(
            ["cargo", "build", "--workspace", "--bin", "vox", "--bin", "vox-mod-studio", "--bin", "vox-launcher", "--release"]
        )
        for name in names:
            published = self.bin_directory / f"{name}{engine.EXECUTABLE_SUFFIX}"
            self.assertEqual(published.read_text(encoding="utf-8"), name)

    def test_dev_build_compiles_debug_engine_with_tracy(self) -> None:
        debug_directory = self.build_directory.parent / "debug"
        debug_directory.mkdir()
        (debug_directory / f"vox{engine.EXECUTABLE_SUFFIX}").write_text("dev", encoding="utf-8")
        with mock.patch.object(engine, "run_checked") as run_checked:
            engine.build_engine(engine.EngineOptions(debug_output_name="vox-debug"))
        self.assertEqual(
            run_checked.call_args_list,
            [
                mock.call(["cargo", "build", "--workspace", "--bin", "vox"]),
                mock.call(["cargo", "build", "--workspace", "--bin", "vox", "--features", "tracy"]),
            ],
        )
        for name in ("vox", "vox-debug"):
            published = self.bin_directory / f"{name}{engine.EXECUTABLE_SUFFIX}"
            self.assertEqual(published.read_text(encoding="utf-8"), "dev")

    def test_release_build_also_compiles_the_debug_engine(self) -> None:
        debug_directory = self.build_directory.parent / "debug"
        debug_directory.mkdir()
        (debug_directory / f"vox{engine.EXECUTABLE_SUFFIX}").write_text("dev", encoding="utf-8")
        (self.build_directory / f"vox{engine.EXECUTABLE_SUFFIX}").write_text("release", encoding="utf-8")
        with mock.patch.object(engine, "run_checked") as run_checked:
            engine.build_engine(engine.EngineOptions(release=True, debug_output_name="vox-debug"))
        self.assertEqual(
            run_checked.call_args_list,
            [
                mock.call(["cargo", "build", "--workspace", "--bin", "vox", "--release"]),
                mock.call(["cargo", "build", "--workspace", "--bin", "vox", "--features", "tracy"]),
            ],
        )
        for name, content in (("vox", "release"), ("vox-debug", "dev")):
            published = self.bin_directory / f"{name}{engine.EXECUTABLE_SUFFIX}"
            self.assertEqual(published.read_text(encoding="utf-8"), content)

    def test_tracy_command_passes_tracy_flag_to_engine(self) -> None:
        options, extra_arguments = create_parser().parse_known_args(["tracy", "--config", "a.ini"])
        with mock.patch.object(commands, "open_profiler"):
            with mock.patch.object(commands, "build_all"):
                with mock.patch.object(commands, "launch_engine", return_value=0) as launch_engine:
                    options.handler(options, extra_arguments)
                    launch_engine.assert_called_once_with(["--tracy", "--config", "a.ini"], wait=True)
                    launch_engine.reset_mock()
                    options.handler(options, ["--tracy", "--config", "a.ini"])
                    launch_engine.assert_called_once_with(["--tracy", "--config", "a.ini"], wait=True)

    def test_launcher_command_publishes_the_debug_engine(self) -> None:
        options, extra_arguments = create_parser().parse_known_args(["launcher"])
        with mock.patch.object(commands, "build_all") as build_all:
            with mock.patch.object(commands, "launch_launcher", return_value=0):
                options.handler(options, extra_arguments)
        self.assertEqual(build_all.call_args.args[1].debug_output_name, "vox-debug")

    def test_journal_builds_and_runs_from_bin(self) -> None:
        completed = mock.Mock(returncode=3)
        with mock.patch.object(engine, "run_checked") as run_checked:
            with mock.patch.object(engine.subprocess, "run", return_value=completed) as run:
                self.assertEqual(engine.run_journal(["list", "debug"]), 3)
        run_checked.assert_called_once_with(["cargo", "build", "--workspace", "--bin", "vox-journal"])
        executable = self.build_directory.parent / "debug" / f"vox-journal{engine.EXECUTABLE_SUFFIX}"
        self.assertEqual(run.call_args.args[0], [str(executable), "list", "debug"])
        self.assertEqual(run.call_args.kwargs["cwd"], self.bin_directory)

    def test_launcher_opens_from_bin_without_waiting(self) -> None:
        with mock.patch.object(engine.subprocess, "Popen") as popen:
            self.assertEqual(engine.launch_launcher(["--smoke-test"]), 0)
        command = popen.call_args.args[0]
        self.assertEqual(command[0], str(self.bin_directory / f"vox-launcher{engine.EXECUTABLE_SUFFIX}"))
        self.assertEqual(command[1:], ["--smoke-test"])
        self.assertEqual(popen.call_args.kwargs["cwd"], self.bin_directory)

    def test_run_capture_invokes_python_script(self) -> None:
        completed = mock.Mock(returncode=0)
        with mock.patch.object(engine.subprocess, "run", return_value=completed) as run:
            self.assertEqual(engine.run_capture(["-OutputName", "base"]), 0)
        command = run.call_args.args[0]
        self.assertEqual(command[0], sys.executable)
        self.assertEqual(Path(command[1]).name, "run_perf_capture.py")
        self.assertEqual(command[2:], ["-OutputName", "base"])

    def test_run_capture_compare_invokes_compare_script(self) -> None:
        completed = mock.Mock(returncode=0)
        with mock.patch.object(engine.subprocess, "run", return_value=completed) as run:
            self.assertEqual(engine.run_capture(["compare", "base.json", "curr.json"]), 0)
        command = run.call_args.args[0]
        self.assertEqual(command[0], sys.executable)
        self.assertEqual(Path(command[1]).name, "compare_perf.py")
        self.assertEqual(command[2:], ["base.json", "curr.json"])

    def test_gpu_and_sys_capture_handle_missing_tool(self) -> None:
        with mock.patch.object(engine, "find_nsight_executable", return_value=None):
            self.assertEqual(engine.run_gpu_capture([]), 1)
            self.assertEqual(engine.run_sys_capture([]), 1)

    def test_gpu_capture_bundles_forwarded_args_and_uses_working_dir(self) -> None:
        completed = mock.Mock(returncode=0)
        with (
            mock.patch.object(engine, "find_nsight_executable", return_value=Path("ngfx-capture.exe")),
            mock.patch.object(engine.subprocess, "run", return_value=completed) as run,
        ):
            code = engine.run_gpu_capture(
                ["--capture-frame", "90", "--args", "--config", "a.ini", "--no-record"]
            )
        self.assertEqual(code, 0)
        command = run.call_args.args[0]
        self.assertIn("--working-dir", command)
        self.assertIn("--args=--config a.ini --no-record", command)

    def test_thermal_throttle_detector_ignores_post_exit_idle_drop(self) -> None:
        scripts_dir = Path(__file__).resolve().parents[3] / ".agents" / "skills" / "vox-performance-analysis" / "scripts"
        sys.path.insert(0, str(scripts_dir))
        import run_perf_capture

        before = {"pstate": "P0", "sm_clock_mhz": 1740.0, "temperature_c": 56.0}
        after_idle = {"pstate": "P3", "sm_clock_mhz": 210.0, "temperature_c": 65.0}
        self.assertFalse(run_perf_capture.detect_thermal_throttle(before, after_idle, []))

        hot = {"pstate": "P0", "sm_clock_mhz": 1740.0, "temperature_c": 85.0}
        self.assertTrue(run_perf_capture.detect_thermal_throttle(before, hot, []))

        active_drop = [
            {"pstate": "P0", "sm_clock_mhz": 1740.0, "temperature_c": 72.0},
            {"pstate": "P0", "sm_clock_mhz": 1400.0, "temperature_c": 78.0},
        ]
        self.assertTrue(run_perf_capture.detect_thermal_throttle(before, after_idle, active_drop))

        active_stable = [
            {"pstate": "P0", "sm_clock_mhz": 1740.0, "temperature_c": 68.0},
            {"pstate": "P0", "sm_clock_mhz": 1680.0, "temperature_c": 71.0},
        ]
        self.assertFalse(run_perf_capture.detect_thermal_throttle(before, after_idle, active_stable))

    def test_perf_scripts_handle_nan_and_compare_regressions(self) -> None:
        scripts_dir = Path(__file__).resolve().parents[3] / ".agents" / "skills" / "vox-performance-analysis" / "scripts"
        sys.path.insert(0, str(scripts_dir))
        import compare_perf
        import extract_tracy_data

        self.assertEqual(extract_tracy_data.parse_finite_float("-nan(ind)"), 0.0)
        self.assertEqual(extract_tracy_data.parse_finite_float("inf"), 0.0)
        self.assertAlmostEqual(extract_tracy_data.parse_finite_float("12.5"), 12.5)

        draws = [{"name": "DrawMeshP1", "total_ms": 30.0}, {"name": "UiPass", "total_ms": 5.0}]
        self.assertIsNone(extract_tracy_data.summarize_geometry([], 0))
        mesh = extract_tracy_data.summarize_geometry(draws, 100)
        self.assertEqual(mesh["pipeline"], "mesh_shader")
        self.assertAlmostEqual(mesh["total_ms_per_frame"], 0.3)
        expansion = {"name": "ExpandGeometryP1", "total_ms": 10.0}
        compute = extract_tracy_data.summarize_geometry([*draws, expansion], 100)
        self.assertEqual(compute["pipeline"], "compute")
        self.assertAlmostEqual(compute["assembly_ms_per_frame"], 0.1)
        self.assertAlmostEqual(compute["total_ms_per_frame"], 0.4)

        baseline = {
            "global_frames": {"median": 8.0, "p95": 12.0},
            "phases": {"look_around": {"frames": {"median": 8.0}}},
            "gpu_zones": [{"name": "MeshDraw", "mean_ms": 3.0}],
            "plots": {"VRAM/VmaAllocatedMiB": {"max": 512.0}},
            "untracked_frees": {"ram": 0, "vram": 0, "vram_blocks": 0},
        }
        current_ok = dict(baseline)
        ok_result = compare_perf.compare_metrics(baseline, current_ok)
        self.assertTrue(ok_result["passed"])

        current_bad = {
            "meta": {"thermal_throttle_warning": True},
            "global_frames": {"median": 10.0, "p95": 16.0},
            "phases": {"look_around": {"frames": {"median": 10.0}}},
            "gpu_zones": [{"name": "MeshDraw", "mean_ms": 4.0}],
            "plots": {"VRAM/VmaAllocatedMiB": {"max": 600.0}},
            "untracked_frees": {"ram": 0, "vram": 1, "vram_blocks": 0},
        }
        bad_result = compare_perf.compare_metrics(baseline, current_bad)
        self.assertFalse(bad_result["passed"])
        self.assertTrue(len(bad_result["warnings"]) >= 1)
        self.assertTrue(len(bad_result["regressions"]) >= 4)


class PackageTests(unittest.TestCase):
    def test_copies_slang_compiler_without_llvm_or_unrelated_libraries(self) -> None:
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            binary_directory = root / "slang" / "bin"
            library_directory = root / "slang" / "lib"
            module_directory = library_directory / "slang-standard-module-1"
            destination = root / "package"
            for directory in (binary_directory, module_directory, destination):
                directory.mkdir(parents=True)
            for path in (
                binary_directory / "slangc",
                library_directory / "libslang-compiler.so.0.1",
                library_directory / "libslang-llvm.so",
                library_directory / "libgfx.so",
                module_directory / "neural.slang",
            ):
                path.write_bytes(b"x")
            package.copy_slang_compiler(binary_directory / "slangc", destination)
            copied = sorted(path.relative_to(destination).as_posix() for path in destination.rglob("*") if path.is_file())
            self.assertEqual(
                copied, ["libslang-compiler.so.0.1", "slang-standard-module-1/neural.slang", "slangc"]
            )


class ContentTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary_directory.cleanup)
        self.root = Path(self.temporary_directory.name).resolve()

    def test_build_pack_tools_uses_workspace_flag(self) -> None:
        bin_dir = self.root / "bin"
        debug_dir = self.root / "target" / "debug"
        bin_dir.mkdir(parents=True)
        debug_dir.mkdir(parents=True)
        for name in content.PACK_TOOLS:
            (debug_dir / f"{name}{content.EXECUTABLE_SUFFIX}").write_text(name, encoding="utf-8")
        with (
            mock.patch.object(content, "REPOSITORY_ROOT", self.root),
            mock.patch.object(content, "BIN_DIRECTORY", bin_dir),
            mock.patch.object(content, "find_tool", return_value="cargo"),
            mock.patch.object(content, "report"),
            mock.patch.object(content, "run_checked") as run_checked,
        ):
            content.build_pack_tools()
        run_checked.assert_called_once_with(
            ["cargo", "build", "--workspace", "--bin", "vox-mod", "--bin", "vox-pack"]
        )

    def test_build_core_wasm_skips_when_unchanged_and_rebuilds_on_source_change(self) -> None:
        ecs_dir = self.root / "mods" / "core" / "ecs"
        wasm_workspace = self.root / "mods" / "core" / ".vox-projects" / "rust"
        manifest = wasm_workspace / "unified" / "ecs_core" / "Cargo.toml"
        built_wasm = wasm_workspace / "target" / content.WASM_TARGET / "release" / "vox_ecs_core.wasm"
        published_wasm = ecs_dir / "core.wasm"
        source_rs = ecs_dir / "core.rs"
        for path in (manifest.parent, built_wasm.parent, ecs_dir):
            path.mkdir(parents=True, exist_ok=True)
        manifest.write_text("[package]\nname = \"vox_ecs_core\"\n", encoding="utf-8")
        source_rs.write_text("pub fn tick() {}\n", encoding="utf-8")
        built_wasm.write_bytes(b"wasm-v1")
        state = BuildState(self.root, self.root / "state.json")
        with (
            mock.patch.object(content, "REPOSITORY_ROOT", self.root),
            mock.patch.object(content, "CORE_MOD_DIRECTORY", self.root / "mods" / "core"),
            mock.patch.object(content, "WASM_WORKSPACE", wasm_workspace),
            mock.patch.object(content, "WASM_MANIFEST", manifest),
            mock.patch.object(content, "find_tool", return_value="cargo"),
            mock.patch.object(content, "report"),
            mock.patch.object(content, "run_checked") as run_checked,
        ):
            content.build_core_wasm(state)
            self.assertEqual(run_checked.call_count, 1)
            self.assertEqual(published_wasm.read_bytes(), b"wasm-v1")
            content.build_core_wasm(state)
            self.assertEqual(run_checked.call_count, 1)
            source_rs.write_text("pub fn tick() { let _ = 1; }\n", encoding="utf-8")
            content.build_core_wasm(state)
            self.assertEqual(run_checked.call_count, 2)


if __name__ == "__main__":
    unittest.main()
