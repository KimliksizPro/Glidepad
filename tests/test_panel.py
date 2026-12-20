import importlib.util
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("control", ROOT / "packaging/semih.touchpad/control.py")
control = importlib.util.module_from_spec(spec)
spec.loader.exec_module(control)


class PanelTest(unittest.TestCase):
    def test_preserve_comments_and_clip_speed(self):
        text = "pointer_speed = 56 # factory setting\nzoom_enabled = false\n"
        for value, expected in [(-9, 0), (40, 40), (200, 100)]:
            new = control.update(text, "pointer_speed", value)
            self.assertIn("# factory setting", new)
            self.assertEqual(tomllib.loads(new), dict(pointer_speed=expected, zoom_enabled=False))

    def test_add_to_existing_profile(self):
        new = control.update("smooth_scroll = true\n", "pointer_speed", 56)
        self.assertEqual(tomllib.loads(new), dict(pointer_speed=56, smooth_scroll=True))

    def test_reject_unknown_key(self):
        with self.assertRaises(ValueError):
            control.update("", "device_name", 20)

    def test_restore_failed_reload(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "config.toml"
            original = "pointer_speed = 56\n"
            path.write_text(original)
            with patch.object(control, "CFG", path), patch.object(control, "run", side_effect=["ok", "bad config", "ok"]):
                with self.assertRaises(RuntimeError):
                    control.change("pointer_speed", 70)
            self.assertEqual(path.read_text(), original)
