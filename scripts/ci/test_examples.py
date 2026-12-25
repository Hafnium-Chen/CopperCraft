"""An example that has a generator is exactly what the generator writes (#848)."""
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

EXAMPLES = Path(__file__).resolve().parents[2] / "examples"


class Generated(unittest.TestCase):
    def test_every_generator_writes_the_design_in_the_repo(self):
        generators = sorted(EXAMPLES.glob("*/gen.py"))
        self.assertTrue(generators)
        for gen in generators:
            with self.subTest(gen.parent.name), tempfile.TemporaryDirectory() as tmp:
                out = Path(tmp) / "design.json"
                env = {**os.environ, "PYTHONDONTWRITEBYTECODE": "1"}
                subprocess.run([sys.executable, str(gen), "all", str(out)], check=True, stdout=subprocess.DEVNULL, env=env)
                same = out.read_bytes() == (gen.parent / "design.json").read_bytes()
                self.assertTrue(same, f"{gen.parent.name}: change gen.py and run it; do not edit design.json by hand")


if __name__ == "__main__":
    unittest.main()
