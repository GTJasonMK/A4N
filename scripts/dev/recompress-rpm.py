#!/usr/bin/env python3
"""Recompress a Tauri RPM's CPIO payload before signing the installer."""

import argparse
import hashlib
import lzma
import struct
import tempfile
from pathlib import Path


RPM_HEADER_MAGIC = b"\x8e\xad\xe8\x01\0\0\0\0"
HEADER_PREFIX = struct.Struct(">8sII")
INDEX_ENTRY = struct.Struct(">IIII")
RPM_SIGNATURE_REGION = 62
RPM_SIGNATURE_SHA256 = 273
RPM_ARCH = 1022
RPM_PAYLOAD_FORMAT = 1124
RPM_PAYLOAD_COMPRESSOR = 1125
RPM_PAYLOAD_FLAGS = 1126
RPM_PAYLOAD_SHA256 = 5092
RPM_PAYLOAD_DIGEST_ALGORITHM = 5093
RPM_PAYLOAD_SHA256_ALT = 5097
RPM_SHA256 = b"\0\0\0\x08"
RPM_STRING = 6
RPM_STRING_ARRAY = 8
RPM_INT32 = 4
MIB = 1024 * 1024


def read_exact(source, size):
    data = source.read(size)
    if len(data) != size:
        raise ValueError("Truncated RPM header")
    return data


class RpmHeader:
    def __init__(self, source):
        prefix = read_exact(source, HEADER_PREFIX.size)
        magic, count, data_size = HEADER_PREFIX.unpack(prefix)
        index_size = count * INDEX_ENTRY.size
        if magic != RPM_HEADER_MAGIC or index_size + data_size > 16 * MIB:
            raise ValueError("Invalid RPM header")
        index = read_exact(source, index_size)
        self.entries = {
            tag: (kind, offset, length)
            for tag, kind, offset, length in INDEX_ENTRY.iter_unpack(index)
        }
        if len(self.entries) != count:
            raise ValueError("Duplicate RPM header tag")
        self.data_offset = len(prefix) + len(index)
        self.raw = bytearray(prefix + index + read_exact(source, data_size))

    def field(self, tag, expected_type, width=None):
        entry = self.entries.get(tag)
        if not entry or entry[0] != expected_type or entry[2] != 1:
            raise ValueError(f"Unsupported RPM field {tag}")
        start = self.data_offset + entry[1]
        if expected_type in (RPM_STRING, RPM_STRING_ARRAY):
            end = self.raw.find(b"\0", start)
        else:
            end = start + width
        if not start <= end <= len(self.raw) or (width is not None and end - start != width):
            raise ValueError(f"Invalid RPM field length for {tag}")
        return slice(start, end)


def recompress(source_path, destination, full_offline):
    if source_path.resolve() == destination.resolve():
        raise ValueError("RPM output must differ from the input")
    with source_path.open("rb") as source:
        lead = read_exact(source, 96)
        if not lead.startswith(b"\xed\xab\xee\xdb"):
            raise ValueError("Invalid RPM lead")
        signature = RpmHeader(source)
        if signature.entries.keys() != {RPM_SIGNATURE_REGION, RPM_SIGNATURE_SHA256}:
            raise ValueError("Expected a Tauri RPM with a SHA-256 header digest and no embedded signature")
        padding = read_exact(source, (-source.tell()) % 8)
        if any(padding):
            raise ValueError("Invalid RPM signature padding")
        header = RpmHeader(source)
        payload_offset = source.tell()
        header_sha = signature.field(RPM_SIGNATURE_SHA256, RPM_STRING, 64)
        compressed_sha = header.field(RPM_PAYLOAD_SHA256, RPM_STRING_ARRAY, 64)
        uncompressed_sha = header.field(RPM_PAYLOAD_SHA256_ALT, RPM_STRING_ARRAY, 64)
        flags = header.field(RPM_PAYLOAD_FLAGS, RPM_STRING, 1)
        if (header.raw[header.field(RPM_PAYLOAD_FORMAT, RPM_STRING)] != b"cpio"
                or header.raw[header.field(RPM_PAYLOAD_COMPRESSOR, RPM_STRING)] != b"xz"
                or header.raw[header.field(RPM_PAYLOAD_DIGEST_ALGORITHM, RPM_INT32, 4)] != RPM_SHA256):
            raise ValueError("Expected the Tauri XZ/CPIO payload with SHA-256 digests")
        if signature.raw[header_sha] != hashlib.sha256(header.raw).hexdigest().encode():
            raise ValueError("RPM header digest mismatch")
        if header.raw[compressed_sha] != hashlib.file_digest(source, "sha256").hexdigest().encode():
            raise ValueError("RPM payload digest mismatch")
        source.seek(payload_offset)
        if source.read(6) != b"\xfd7zXZ\0":
            raise ValueError("Invalid XZ payload")
        source.seek(payload_offset)

        filters = []
        if header.raw[header.field(RPM_ARCH, RPM_STRING)] in (b"x86_64", b"i386", b"i686"):
            filters.append({"id": lzma.FILTER_X86})
        # RPM defaults to a 100 MiB decoder limit, including XZ overhead.
        filters.append({"id": lzma.FILTER_LZMA2, "preset": 9,
                        "dict_size": (96 if full_offline else 64) * MIB})
        with tempfile.TemporaryDirectory(dir=destination.parent, prefix=".a4n-rpm-") as directory:
            staged = Path(directory) / "output.rpm"
            with staged.open("w+b") as output:
                for data in (lead, signature.raw, padding, header.raw):
                    output.write(data)
                raw_digest = hashlib.sha256()
                with lzma.LZMAFile(source, format=lzma.FORMAT_XZ) as original:
                    with lzma.LZMAFile(output, "w", check=lzma.CHECK_CRC64, filters=filters) as updated:
                        for chunk in iter(lambda: original.read(MIB), b""):
                            raw_digest.update(chunk)
                            updated.write(chunk)
                output.flush()
                output.seek(payload_offset)
                header.raw[compressed_sha] = hashlib.file_digest(output, "sha256").hexdigest().encode()
                header.raw[uncompressed_sha] = raw_digest.hexdigest().encode()
                header.raw[flags] = b"9"
                signature.raw[header_sha] = hashlib.sha256(header.raw).hexdigest().encode()
                output.seek(len(lead))
                for data in (signature.raw, padding, header.raw):
                    output.write(data)
            staged.replace(destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full-offline", action="store_true")
    parser.add_argument("source", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    try:
        recompress(args.source, args.destination, args.full_offline)
    except (OSError, ValueError, lzma.LZMAError) as error:
        parser.exit(1, f"{error}\n")
