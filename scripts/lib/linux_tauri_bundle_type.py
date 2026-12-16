import argparse
import mmap
from pathlib import Path


MARKER = b"__TAURI_BUNDLE_TYPE_VAR_"


def main():
    parser = argparse.ArgumentParser(description="Check or reset the Linux Tauri bundle type marker.")
    parser.add_argument("program", type=Path)
    parser.add_argument("--expect", choices=("deb", "rpm", "app"))
    args = parser.parse_args()
    with args.program.open("rb" if args.expect else "r+b") as program:
        access = mmap.ACCESS_READ if args.expect else mmap.ACCESS_WRITE
        with mmap.mmap(program.fileno(), 0, access=access) as contents:
            start = contents.find(MARKER)
            if start < 0 or contents.find(MARKER, start + len(MARKER)) >= 0:
                parser.error(f"expected one Tauri bundle type marker in {args.program}")
            start += len(MARKER)
            kind = contents[start:start + 3]
            if kind not in (b"UNK", b"DEB", b"RPM", b"APP"):
                parser.error(f"unknown Tauri bundle type {kind!r} in {args.program}")
            if args.expect:
                if kind != args.expect.upper().encode():
                    parser.error(f"expected {args.expect}, found {kind.decode().lower()} in {args.program}")
            elif kind != b"UNK":
                contents[start:start + 3] = b"UNK"


if __name__ == "__main__":
    main()
