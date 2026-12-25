import json
import os
import sys
import tempfile
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from cleanup import cargo_locks, old_incremental_caches, superseded_units
from commands import create_parser
from incremental import BuildState, BuildStep, parse_dependencies
from project import BuildError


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


class CleanupTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary_directory.cleanup)
        self.root = Path(self.temporary_directory.name)

    def unit(self, package: str, name: str, kind: str, modified_at: int, features: str = "[]") -> Path:
        directory = self.root / package / name
        (directory / "fingerprint").mkdir(parents=True)
        fingerprint = directory / "fingerprint" / f"{kind}.json"
        fingerprint.write_text(json.dumps({"target": 1, "profile": 2, "features": features}), encoding="utf-8")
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
        }
        for arguments, expected in cases.items():
            self.assertEqual(create_parser().parse_known_args(arguments)[1], expected)


if __name__ == "__main__":
    unittest.main()
