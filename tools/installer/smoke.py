"""A release build's programs, checked on the machine that built them (release.yml) before they
are packed: each is a Windows program for the processor its files are named for.

    python tools/installer/smoke.py <folder with the programs> <x64|arm64|x86>
"""
import os
import struct
import sys

# Each processor as a Windows (PE) program says it.
PE = {"x64": 0x8664, "arm64": 0xAA64, "x86": 0x014C}
PROGRAMS = ["customdownloadmanager", "customdownloadmanager-nmhost"]


def machine(path):
    """The PE machine number of the program at `path`."""
    with open(path, "rb") as f:
        head = f.read(4096)
    if head[:2] != b"MZ":
        sys.exit(f"{path}: not a Windows program")
    pe = struct.unpack_from("<I", head, 0x3C)[0]
    if head[pe:pe + 4] != b"PE\0\0":
        sys.exit(f"{path}: not a Windows program")
    return struct.unpack_from("<H", head, pe + 4)[0]


def main():
    if len(sys.argv) != 3 or sys.argv[2] not in PE:
        sys.exit(__doc__)
    folder, arch = sys.argv[1], sys.argv[2]
    for p in PROGRAMS:
        got = machine(os.path.join(folder, p + ".exe"))
        if got != PE[arch]:
            sys.exit(f"{p}: built for machine {got:#x}, not {arch} ({PE[arch]:#x})")
        print(f"{p}.exe: {arch}")


if __name__ == "__main__":
    main()
