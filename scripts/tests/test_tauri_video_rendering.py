#!/usr/bin/env python3
"""检查桌面启动函数在运行应用前配置视频渲染，并保留显式环境设置。"""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
VARIABLES = ("WEBKIT_GST_DISABLE_GL_SINK", "WEBKIT_DISABLE_DMABUF_RENDERER")


@unittest.skipUnless(sys.platform == "linux", "WebKitGTK configuration is Linux-only")
class TauriVideoRenderingTest(unittest.TestCase):
    def test_video_sink_is_configured_before_tauri_starts(self):
        (ROOT / "data").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(
            prefix="video-startup-test-", dir=ROOT / "data"
        ) as directory:
            scratch = Path(directory)
            shutil.copyfile(
                ROOT / "crates/host/a4n-tauri/src/video_rendering.rs",
                scratch / "video_rendering.rs",
            )
            probe = scratch / "probe.rs"
            probe.write_text(
                'mod video_rendering;\n'
                'fn main() { video_rendering::run(|| println!("{}/{}", '
                'std::env::var("WEBKIT_GST_DISABLE_GL_SINK").unwrap_or_default(), '
                'std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER").unwrap_or_default())); }\n'
            )
            binary = scratch / "desktop-startup"
            subprocess.run(
                ["rustc", "--edition=2024", str(probe), "-o", str(binary)],
                check=True, timeout=30, capture_output=True, text=True,
            )
            for configured, expected in [
                ((None, None), "1/1"), (("0", None), "0/1"),
                ((None, "0"), "1/0"), (("0", "0"), "0/0"),
                (("1", "1"), "1/1"),
            ]:
                with self.subTest(configured=configured):
                    env = os.environ.copy()
                    for variable, value in zip(VARIABLES, configured):
                        env.pop(variable, None)
                        if value is not None:
                            env[variable] = value
                    result = subprocess.run(
                        [str(binary)], env=env, check=True, timeout=5,
                        capture_output=True, text=True,
                    )
                    self.assertEqual(result.stdout.strip(), expected)


if __name__ == "__main__":
    unittest.main()
