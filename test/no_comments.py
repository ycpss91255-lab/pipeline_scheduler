import ast
import io
import os
import re
import sys
import tokenize

SKIP_DIRS = {".git", "target", ".cargo-home", "build", "install", "log", ".ros_ws", ".base", "node_modules"}
SELFTEST_DIR = os.path.join("test", "fixtures", "no_comments")
GENERATED = "compose.yaml"

ALLOWED = [
    re.compile(r"^#\s*shellcheck\s"),
    re.compile(r"^(#|//)\s*SPDX-[A-Za-z-]+:"),
]


def allowed(text, line, kind):
    if line == 1 and text.startswith("#!") and not text.startswith("#!["):
        return True
    if kind == "dockerfile" and re.match(r"^#\s*(syntax\s*=|hadolint\s+ignore=)", text):
        return True
    return any(p.match(text) for p in ALLOWED)


def kind_of(path):
    name = os.path.basename(path)
    if name == "justfile":
        return "shell"
    if name == "CMakeLists.txt" or name.endswith(".cmake"):
        return "cmake"
    if name == "Dockerfile" or name.startswith("Dockerfile.") or name.endswith(".dockerfile"):
        return "dockerfile"
    ext = os.path.splitext(name)[1]
    return {
        ".rs": "rust",
        ".sh": "shell",
        ".bash": "shell",
        ".bats": "shell",
        ".py": "python",
        ".yml": "yaml",
        ".yaml": "yaml",
        ".toml": "toml",
        ".msg": "msg",
        ".srv": "msg",
        ".action": "msg",
    }.get(ext)


def line_of(text, pos):
    return text.count("\n", 0, pos) + 1


def rest_of_line(text, pos):
    end = text.find("\n", pos)
    return text[pos:] if end < 0 else text[pos:end]


def is_ident(c):
    return c.isalnum() or c == "_"


def rust_comments(text):
    out = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if text.startswith("//", i):
            out.append((line_of(text, i), rest_of_line(text, i)))
            j = text.find("\n", i)
            i = n if j < 0 else j
        elif text.startswith("/*", i):
            out.append((line_of(text, i), rest_of_line(text, i)))
            depth, i = 1, i + 2
            while i < n and depth:
                if text.startswith("/*", i):
                    depth, i = depth + 1, i + 2
                elif text.startswith("*/", i):
                    depth, i = depth - 1, i + 2
                else:
                    i += 1
        elif c in "rbc" and (i == 0 or not is_ident(text[i - 1])):
            m = re.compile(r"(?:br|cr|r)(#*)\"").match(text, i)
            if m:
                close = '"' + m.group(1)
                j = text.find(close, m.end())
                i = n if j < 0 else j + len(close)
            else:
                j = i
                while j < n and is_ident(text[j]):
                    j += 1
                i = j
        elif is_ident(c):
            j = i
            while j < n and is_ident(text[j]):
                j += 1
            i = j
        elif c == '"':
            i += 1
            while i < n and text[i] != '"':
                i += 2 if text[i] == "\\" else 1
            i += 1
        elif c == "'":
            if i + 1 < n and text[i + 1] == "\\":
                j = text.find("'", i + 2)
                i = n if j < 0 else j + 1
            elif i + 2 < n and text[i + 2] == "'":
                i += 3
            else:
                i += 1
        else:
            i += 1
    return out


HEREDOC = re.compile(r"<<(-?)\s*(?:'([^']*)'|\"([^\"]*)\"|\\?([A-Za-z_][A-Za-z0-9_]*))")


def shell_comments(text):
    out = []
    i, n = 0, len(text)
    pending = []
    line_start = 0

    def word_start(k):
        if k == 0:
            return True
        return text[k - 1] in " \t\n;&|()`"

    while i < n:
        c = text[i]
        if c == "\n":
            i += 1
            for strip, delim, lang in pending:
                body_start = i
                body = []
                while i < n:
                    e = text.find("\n", i)
                    e = n if e < 0 else e
                    raw = text[i:e]
                    i = e + 1
                    if (raw.lstrip("\t") if strip else raw) == delim:
                        break
                    body.append(raw)
                if lang == "python":
                    base = line_of(text, body_start) - 1
                    for ln, t in python_comments("\n".join(body) + "\n", shebang_ok=False):
                        out.append((base + ln, t))
            pending = []
            line_start = i
        elif c == "\\":
            i += 2
        elif c == "'":
            j = text.find("'", i + 1)
            i = n if j < 0 else j + 1
        elif c == "$" and text.startswith("$'", i):
            i += 2
            while i < n and text[i] != "'":
                i += 2 if text[i] == "\\" else 1
            i += 1
        elif c == '"':
            i += 1
            while i < n and text[i] != '"':
                i += 2 if text[i] == "\\" else 1
            i += 1
        elif c == "$" and text.startswith("${", i):
            depth, i = 1, i + 2
            while i < n and depth:
                if text[i] == "{":
                    depth += 1
                elif text[i] == "}":
                    depth -= 1
                i += 1
        elif c == "$" and i + 1 < n and text[i + 1] == "#":
            i += 2
        elif text.startswith("<<<", i):
            i += 3
        elif text.startswith("<<", i):
            m = HEREDOC.match(text, i)
            if m:
                delim = m.group(2) if m.group(2) is not None else m.group(3) if m.group(3) is not None else m.group(4)
                lang = "python" if re.search(r"\bpython3?\b", text[line_start:i]) else None
                pending.append((m.group(1) == "-", delim, lang))
                i = m.end()
            else:
                i += 2
        elif c == "#" and word_start(i):
            out.append((line_of(text, i), rest_of_line(text, i)))
            j = text.find("\n", i)
            i = n if j < 0 else j
        else:
            i += 1
    return out


def python_comments(text, shebang_ok=True):
    out = []
    try:
        for tok in tokenize.generate_tokens(io.StringIO(text).readline):
            if tok.type == tokenize.COMMENT:
                out.append((tok.start[0], tok.string))
    except (tokenize.TokenError, IndentationError, SyntaxError) as e:
        out.append((1, f"<python tokenize error: {e}>"))
        return out
    try:
        tree = ast.parse(text)
    except SyntaxError as e:
        out.append((1, f"<python parse error: {e}>"))
        return out
    for node in ast.walk(tree):
        if isinstance(node, ast.Expr) and isinstance(node.value, ast.Constant) and isinstance(node.value.value, str):
            first = node.value.value.strip().split("\n")[0]
            out.append((node.lineno, f'"""{first}'))
    return sorted(out)


def hash_line_comments(text, quote_chars, triple=False, bracket=False, escapes=True):
    out = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if triple and (text.startswith('"""', i) or text.startswith("'''", i)):
            q = text[i : i + 3]
            i += 3
            while i < n and not text.startswith(q, i):
                i += 2 if (q == '"""' and text[i] == "\\") else 1
            i += 3
        elif c in quote_chars:
            i += 1
            while i < n and text[i] != c and text[i] != "\n":
                i += 2 if (escapes and c == '"' and text[i] == "\\") else 1
            i += 1
        elif bracket and c == "[":
            m = re.compile(r"\[(=*)\[").match(text, i)
            if m:
                close = "]" + m.group(1) + "]"
                j = text.find(close, m.end())
                i = n if j < 0 else j + len(close)
            else:
                i += 1
        elif escapes and c == "\\":
            i += 2
        elif c == "#":
            out.append((line_of(text, i), rest_of_line(text, i)))
            if bracket and re.compile(r"#\[(=*)\[").match(text, i):
                m = re.compile(r"#\[(=*)\[").match(text, i)
                close = "]" + m.group(1) + "]"
                j = text.find(close, m.end())
                i = n if j < 0 else j + len(close)
            else:
                j = text.find("\n", i)
                i = n if j < 0 else j
        else:
            i += 1
    return out


def yaml_comments(text):
    out = []
    block_indent = None
    for ln, line in enumerate(text.split("\n"), 1):
        stripped = line.lstrip(" ")
        indent = len(line) - len(stripped)
        if block_indent is not None:
            if stripped == "" or indent > block_indent:
                if stripped.startswith("#"):
                    out.append((ln, stripped))
                continue
            block_indent = None
        i, n = 0, len(line)
        quote = None
        while i < n:
            c = line[i]
            if quote:
                if quote == "'" and line.startswith("''", i):
                    i += 2
                    continue
                if quote == '"' and c == "\\":
                    i += 2
                    continue
                if c == quote:
                    quote = None
                i += 1
                continue
            if c in "'\"" and (i == 0 or line[i - 1] in " \t[{,") and (i == 0 or line[:i].strip() == "" or re.search(r"(:|-|\[|\{|,)\s*$", line[:i])):
                quote = c
                i += 1
                continue
            if c == "#" and (i == 0 or line[i - 1] in " \t"):
                out.append((ln, line[i:]))
                break
            i += 1
        body = re.sub(r"\s+#.*$", "", line).rstrip()
        if re.search(r"(^|[:\-]\s*)[|>][+\-0-9]*$", body):
            block_indent = indent
    return out


def dockerfile_comments(text):
    return [(ln, l.strip()) for ln, l in enumerate(text.split("\n"), 1) if l.lstrip().startswith("#")]


LEXERS = {
    "rust": rust_comments,
    "shell": shell_comments,
    "python": python_comments,
    "yaml": yaml_comments,
    "toml": lambda t: hash_line_comments(t, "\"'", triple=True),
    "cmake": lambda t: hash_line_comments(t, '"', bracket=True),
    "msg": lambda t: hash_line_comments(t, "\"'", escapes=False),
    "dockerfile": dockerfile_comments,
}


def check_file(path, display):
    kind = kind_of(path)
    if kind is None:
        return []
    with open(path, encoding="utf-8") as f:
        text = f.read()
    found = []
    for ln, snippet in LEXERS[kind](text):
        if not allowed(snippet.strip(), ln, kind):
            found.append((display, ln, snippet.strip()))
    return found


def walk(root, exclude=()):
    vendored = os.path.join(os.path.realpath(root), ".base") + os.sep
    for dirpath, dirnames, filenames in os.walk(root):
        rel = os.path.relpath(dirpath, root)
        dirnames[:] = sorted(
            d for d in dirnames
            if d not in SKIP_DIRS and os.path.normpath(os.path.join(rel, d)) not in exclude
        )
        for name in sorted(filenames):
            path = os.path.join(dirpath, name)
            if os.path.realpath(path).startswith(vendored):
                continue
            rel_path = os.path.normpath(os.path.relpath(path, root))
            if rel_path in exclude:
                continue
            if kind_of(path):
                yield path, rel_path


def scan(root):
    found = []
    for path, rel in walk(root, exclude={SELFTEST_DIR, GENERATED}):
        found += check_file(path, rel)
    for f, ln, snippet in found:
        print(f"{f}:{ln}: {snippet}")
    files = len({f for f, _, _ in found})
    if found:
        print(f"no_comments: FAIL {len(found)} comment(s) in {files} file(s)")
        return 1
    print("no_comments: ok, no comments in scope")
    return 0


def selftest(fixdir):
    expected = set()
    with open(os.path.join(fixdir, "expected.txt"), encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:
                expected.add(line)
    got = set()
    for path, rel in walk(fixdir):
        for f, ln, _ in check_file(path, rel):
            got.add(f"{f}:{ln}")
    missed = sorted(expected - got)
    extra = sorted(got - expected)
    for m in missed:
        print(f"no_comments selftest: missed {m}")
    for x in extra:
        print(f"no_comments selftest: false positive {x}")
    if missed or extra:
        print(f"no_comments selftest: FAIL ({len(missed)} missed, {len(extra)} false positive)")
        return 1
    print(f"no_comments selftest: ok ({len(expected)} expected comments found, no false positives)")
    return 0


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "selftest":
        sys.exit(selftest(sys.argv[2]))
    if len(sys.argv) == 3 and sys.argv[1] == "scan":
        sys.exit(scan(sys.argv[2]))
    print("usage: no_comments.py selftest <fixture-dir> | scan <root>", file=sys.stderr)
    sys.exit(2)
