"""Package an already built native release on the current GitHub runner."""
import os
import platform
import plistlib
import shutil
import subprocess
import sys
import tempfile
import tomllib
import zipfile
from pathlib import Path

manifest = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))
version = manifest["package"]["version"]
arch = platform.machine().lower()
release = Path("target/release")
dist = Path("dist")


def run(*args):
    subprocess.run(args, check=True)


def macos(stage):
    app = stage / "AuroraPDF.app"
    contents = app / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    resources = contents / "Resources"
    resources.mkdir()
    shutil.copy2(release / "aurora-pdf", contents / "MacOS")
    shutil.copy2("assets/icons/icon.icns", resources)
    shutil.copy2("LICENSE", resources)
    (contents / "Info.plist").write_bytes(plistlib.dumps({
        "CFBundleName": "AuroraPDF",
        "CFBundleDisplayName": "AuroraPDF",
        "CFBundleExecutable": "aurora-pdf",
        "CFBundleIdentifier": "com.theonegis.aurorapdf",
        "CFBundleIconFile": "icon.icns",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "CFBundleDevelopmentRegion": "zh_CN",
        "NSHighResolutionCapable": True,
        "NSAppTransportSecurity": {"NSAllowsLocalNetworking": True},
        "AuroraPDFGitCommit": os.environ.get("GITHUB_SHA", ""),
    }))
    run("codesign", "--force", "--sign", "-", app)
    run("codesign", "--verify", "--deep", "--strict", app)
    (stage / "Applications").symlink_to("/Applications")
    dmg = dist / f"AuroraPDF-{version}-macOS-{arch}.dmg"
    run("hdiutil", "create", "-volname", "AuroraPDF", "-srcfolder", stage, "-format", "UDZO", dmg)
    run("hdiutil", "verify", dmg)


def linux(stage):
    stage.chmod(0o755)
    for source, destination, mode in manifest["package"]["metadata"]["deb"]["assets"]:
        path = stage / destination
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, path)
        path.chmod(int(mode, 8))
    shutil.copyfile("LICENSE", stage / "usr/share/doc/aurora-pdf/copyright")
    # Include the dynamically loaded PDFium library in dependency detection.
    (stage / "debian").mkdir()
    (stage / "debian/control").write_text("Source: aurora-pdf\n\nPackage: aurora-pdf\nArchitecture: any\n")
    deps = subprocess.check_output([
        "dpkg-shlibdeps", "-O", "usr/bin/aurora-pdf-bin", "usr/lib/aurora-pdf/libpdfium.so"
    ], cwd=stage, text=True).strip().removeprefix("shlibs:Depends=")
    shutil.rmtree(stage / "debian")
    deb_arch = subprocess.check_output(["dpkg", "--print-architecture"], text=True).strip()
    # Debian counts each file in whole KiB and each directory as one KiB.
    installed_size = sum(
        (path.stat().st_size + 1023) // 1024 if path.is_file() else 1
        for path in stage.rglob("*")
    )
    (stage / "DEBIAN").mkdir()
    (stage / "DEBIAN/control").write_text(
        f"Package: aurora-pdf\nVersion: {version}\nArchitecture: {deb_arch}\n"
        f"Installed-Size: {installed_size}\n"
        f"Maintainer: {manifest['package']['authors'][0]}\n"
        f"Depends: {deps}, libvulkan1\n"
        f"Description: {manifest['package']['description']}\n"
    )
    deb = dist / f"aurora-pdf_{version}_{deb_arch}.deb"
    run("dpkg-deb", "--root-owner-group", "--build", stage, deb)
    run("dpkg-deb", "--info", deb)


def windows():
    path = dist / f"AuroraPDF-{version}-Windows-{arch}.zip"
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        for name in ["aurora-pdf.exe", "pdfium.dll", "PDFium-LICENSES.txt"]:
            archive.write(release / name, name)
        archive.write("LICENSE")


if __name__ == "__main__":
    dist.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as folder:
        if sys.platform == "darwin":
            macos(Path(folder))
        elif sys.platform == "linux":
            linux(Path(folder))
        elif sys.platform == "win32":
            windows()
        else:
            raise SystemExit("Unsupported platform")
