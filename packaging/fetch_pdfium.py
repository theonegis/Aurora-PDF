"""Stage pinned native PDFium binaries and license notices. No Python runtime dependency."""
import argparse
import hashlib
import io
import platform
import sys
import urllib.request
import zipfile
from pathlib import Path

# Native runtime from pypdfium2 5.16.0 wheels on PyPI. No Python code is installed.
WHEELS = {
    "linux-arm64": (
        "https://files.pythonhosted.org/packages/40/26/c1983631a34b24cef15ac1176300e0d2fad4f4de18501c6396e80fdf57fe/pypdfium2-5.16.0-py3-none-manylinux_2_17_aarch64.manylinux2014_aarch64.whl",
        "eed3dcd8ca89a4333ba55900ff3ffa69489a09baf36a508828754b1f913134a9",
    ),
    "linux-x64": (
        "https://files.pythonhosted.org/packages/20/28/d021e6719da9ebceb75703cf14f7a497aca52e6540061cee6c3194108fd5/pypdfium2-5.16.0-py3-none-manylinux_2_17_x86_64.manylinux2014_x86_64.whl",
        "0e3db86fab2a61f32fee081bad893fd7935bf2ff48f1dadd4d38d53d27058e75",
    ),
    "windows-x64": (
        "https://files.pythonhosted.org/packages/9d/52/65bdecbc4f7114ec841e10d919226f2e159aee0437ca8f0453d3292389ab/pypdfium2-5.16.0-py3-none-win_amd64.whl",
        "20b6c37a2e88c2f8a446f4c64fa782fb55851202026bff743583be7ea7be47dc",
    ),
    "windows-arm64": (
        "https://files.pythonhosted.org/packages/f7/fa/36bb3ac5865351cf82b9be0d89f686fd126bdac721d4d28a05c9d49e1586/pypdfium2-5.16.0-py3-none-win_arm64.whl",
        "b16e74ee74b5390c96d446d8cb56ebb4f7056c4755ec4ea6a16e637515a21e59",
    ),
}


def host():
    system = {"win32": "windows", "linux": "linux"}.get(sys.platform)
    arch = {"amd64": "x64", "x86_64": "x64", "arm64": "arm64",
            "aarch64": "arm64"}.get(platform.machine().lower())
    return f"{system}-{arch}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", choices=WHEELS, default=host())
    parser.add_argument("--out", type=Path, default=Path("target/debug"))
    args = parser.parse_args()
    if args.target not in WHEELS:
        parser.error("Specify --target for a cross build. macOS uses PDFKit.")
    url, expected = WHEELS[args.target]
    with urllib.request.urlopen(url, timeout=90) as response:
        data = response.read()
    if hashlib.sha256(data).hexdigest() != expected:
        raise SystemExit("PDFium wheel SHA-256 mismatch")
    name = "pdfium.dll" if args.target.startswith("windows") else "libpdfium.so"
    with zipfile.ZipFile(io.BytesIO(data)) as wheel:
        library = wheel.read("pypdfium2_raw/" + name)
        licenses = [path for path in wheel.namelist() if "/licenses/" in path and not path.endswith("/")]
        if not licenses:
            raise SystemExit("Missing PDFium license notices")
        args.out.mkdir(parents=True, exist_ok=True)
        notices = args.out / "PDFium-LICENSES.txt"
        with notices.open("wb") as out:
            for path in licenses:
                out.write(("\n=== " + path + " ===\n").encode())
                out.write(wheel.read(path))
        (args.out / name).write_bytes(library)
        print(args.target, args.out / name, notices)


if __name__ == "__main__":
    main()
