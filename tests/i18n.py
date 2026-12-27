"""Keep built-in UI translations complete, including named format arguments."""
import json
from collections import Counter
from pathlib import Path
import re


CRATES = Path(__file__).resolve().parents[1] / "crates"
STRING = r'("(?:[^"\\]|\\.)*")'
PAIR = rf"{STRING}\s*,\s*{STRING}"
CALL = re.compile(rf"i18n::t\(\s*{STRING}")
FORMAT = re.compile(rf"i18n::fmt!\(\s*{PAIR}")


def fields(template):
    """The Rust compiler also checks argument types and literal braces."""
    raw = json.loads(template)
    return Counter(re.findall(r"{[^{}]*}", raw.replace("{{", "").replace("}}", "")))


def check():
    catalogue = (CRATES / "nexterm-i18n/src/catalog.rs").read_text(encoding="utf-8")
    translations = {json.loads(zh): json.loads(en) for zh, en in re.findall(PAIR, catalogue)}
    labels = set()
    formats = 0
    for source in CRATES.glob("nexterm-*/src/**/*.rs"):
        text = source.read_text(encoding="utf-8")
        labels.update(json.loads(s) for s in CALL.findall(text))
        templates = FORMAT.findall(text)
        assert len(templates) == text.count("i18n::fmt!("), source
        for zh, en in templates:
            assert fields(zh) == fields(en) and json.loads(en).strip(), (source, zh, en)
        formats += len(templates)
    missing = labels - translations.keys()
    assert not missing, sorted(missing)
    print(f"PASS {len(translations)} static translations, {formats} format sites")


if __name__ == "__main__":
    check()
