import re
import sys
from pathlib import Path

cli = re.compile(r"(?<![\w.-])ros2(?=\s|$)")
wrapped = re.compile(
    r"\btimeout\s+(?:-[^\s;&|()]+\s+)*"
    r'(?:[1-9]\d*(?:\.\d+)?[smhd]?|0\.\d*[1-9]\d*[smhd]?|"?\$\{?\w+\}?"?)\s+$'
)
failed = False
for path in sorted(Path("test").rglob("*")):
    if path.suffix not in {".sh", ".bash", ".bats"} or not path.is_file():
        continue
    prefix = ""
    for number, line in enumerate(path.read_text().splitlines(), 1):
        line = prefix + line
        if line.endswith("\\"):
            prefix = line[:-1]
            continue
        prefix = ""
        code = re.split(r"(?:^|\s)#", line, maxsplit=1)[0]
        for call in cli.finditer(code):
            if not wrapped.search(code[:call.start()]):
                print(f"FAIL: {path}:{number}: ros2 CLI without timeout: {line.strip()}")
                failed = True

if failed:
    sys.exit(1)
print("ok:   all ros2 CLI calls in test scripts have a timeout")
