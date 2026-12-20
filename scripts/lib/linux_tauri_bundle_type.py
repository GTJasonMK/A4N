import argparse
import mmap
from pathlib import Path


MARKER = b"__TAURI_BUNDLE_TYPE_VAR_"
UNBUNDLED = MARKER + b"UNK"


def marker_offset(contents):
    offset = contents.find(UNBUNDLED)
    if offset >= 0:
        if contents.find(UNBUNDLED, offset + len(UNBUNDLED)) >= 0:
            raise ValueError("expected one unpatched Tauri bundle type marker")
        return offset
    offset = contents.find(MARKER)
    if offset < 0 or contents.find(MARKER, offset + len(MARKER)) >= 0:
        raise ValueError("expected one Tauri bundle type marker")
    return offset


def main():
    parser = argparse.ArgumentParser(description="Check or reset the Linux Tauri bundle type marker.")
    parser.add_argument("program", type=Path)
    parser.add_argument("--expect", choices=("deb", "rpm", "app"))
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--reference", type=Path, help="the unbundled executable")
    source.add_argument("--offset", type=int, help="the marker offset returned before bundling")
    args = parser.parse_args()
    if args.reference and not args.expect:
        parser.error("--reference requires --expect")
    with args.program.open("rb" if args.expect else "r+b") as program:
        access = mmap.ACCESS_READ if args.expect else mmap.ACCESS_WRITE
        with mmap.mmap(program.fileno(), 0, access=access) as contents:
            try:
                if args.reference:
                    with args.reference.open("rb") as file:
                        with mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as original:
                            start = marker_offset(original)
                            end = start + len(UNBUNDLED)
                            with memoryview(contents) as installed, memoryview(original) as unbundled:
                                if (
                                    original[start:end] != UNBUNDLED
                                    or installed[:start] != unbundled[:start]
                                    or installed[end:] != unbundled[end:]
                                ):
                                    raise ValueError("packaged executable differs outside the bundle type marker")
                else:
                    start = args.offset if args.offset is not None else marker_offset(contents)
            except ValueError as error:
                parser.error(f"{error} in {args.program}")
            if start < 0 or contents[start:start + len(MARKER)] != MARKER:
                parser.error(f"invalid Tauri bundle type marker offset in {args.program}")
            offset = start
            start += len(MARKER)
            kind = contents[start:start + 3]
            if kind not in (b"UNK", b"DEB", b"RPM", b"APP"):
                parser.error(f"unknown Tauri bundle type {kind!r} in {args.program}")
            if args.expect:
                if kind != args.expect.upper().encode():
                    parser.error(f"expected {args.expect}, found {kind.decode().lower()} in {args.program}")
            else:
                if kind != b"UNK":
                    contents[start:start + 3] = b"UNK"
                print(offset)


if __name__ == "__main__":
    main()
