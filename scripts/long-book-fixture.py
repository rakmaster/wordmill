#!/usr/bin/env python3
"""Create a Wordmill performance fixture from Project Gutenberg ebook #1260."""

import argparse
import base64
import json
import re
from pathlib import Path
from urllib.request import urlopen

SOURCE = "https://www.gutenberg.org/cache/epub/1260/"
PORTRAITS = {
    "Mrs. Reed": "p30s.jpg",
    "Jane Eyre": "p311s.jpg",
    "St. John Rivers": "p389s.jpg",
    "Edward Rochester": "p422s.jpg",
}


def fetch(name):
    with urlopen(SOURCE + name, timeout=30) as response:
        return response.read()


def sections(text):
    body = text.split("\nPREFACE\n", 1)[1].split("\n*** END OF", 1)[0]
    parts = re.split(
        r"(?m)^(NOTE TO THE THIRD EDITION|CHAPTER [IVXLCDM]+(?:—CONCLUSION)?)$",
        body,
    )
    titles = ["PREFACE", *parts[1::2]]
    if len(titles) != 40 or titles[-1] != "CHAPTER XXXVIII—CONCLUSION":
        raise ValueError("Expected two front sections and all 38 chapters")
    for title, raw in zip(titles, parts[::2], strict=True):
        paragraphs = re.split(r"\n[ \t]*\n+", raw.strip())
        yield title, "\n".join(" ".join(p.split()) for p in paragraphs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()

    text = fetch("pg1260.txt").decode("utf-8-sig").replace("\r\n", "\n")
    roots = [
        {"id": index, "title": title, "body": body,
         "kind": "Chapter" if title.startswith("CHAPTER ") else "Front"}
        for index, (title, body) in enumerate(sections(text), 1)
    ]
    words = sum(len(node["body"].split()) for node in roots)
    if words < 150_000:
        raise ValueError(f"Expected at least 150,000 words, got {words:,}")

    characters = [
        {"id": index, "name": name,
         "image": base64.b64encode(fetch("images/" + filename)).decode("ascii")}
        for index, (name, filename) in enumerate(PORTRAITS.items(), len(roots) + 1)
    ]
    book = {
        "format_version": 15,
        "title": "Jane Eyre",
        "author": "Charlotte Brontë",
        "roots": roots,
        "characters": characters,
        "next_id": len(roots) + len(characters) + 1,
    }
    with args.output.open("x", encoding="utf-8") as output:
        json.dump(book, output, ensure_ascii=False, indent=2)
        output.write("\n")
    print(f"{args.output} ({words:,} words, {len(roots)} sections, {len(characters)} portraits)")


if __name__ == "__main__":
    main()
