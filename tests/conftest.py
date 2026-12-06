import os
import sys
from pathlib import Path

# Tests instantiate Qt widgets without requiring a physical display.
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

SRC = Path(__file__).parents[1] / "src"
if str(SRC) not in sys.path:
    sys.path.insert(0, str(SRC))
