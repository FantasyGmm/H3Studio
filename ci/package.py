"""Package an already-built, target-specific H3 Studio release."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import shutil
import struct
import subprocess
import tempfile
import zipfile
from check_engine import verify
from media import FILES as WINDOWS_MEDIA

ROOT = Path(__file__).resolve().parents[1]
STUDIO = ROOT / "studio"
CONFIG = json.loads((STUDIO / "tauri.conf.json").read_text(encoding="utf-8"))
NAME = CONFIG["productName"]
VERSION = CONFIG["version"]
DIST = ROOT / "dist"
WINDOWS = {"i686-pc-windows-msvc": ("x86", 0x14C), "x86_64-pc-windows-msvc": ("x64", 0x8664)}
MAC = "aarch64-apple-darwin"


def run(*args):
    subprocess.run(args, check=True)


def windows_package(binary, arch, machine, install=None):
    with binary.open("rb") as f:
        if f.read(2) != b"MZ":
            raise ValueError("Missing DOS header")
        f.seek(0x3C)
        f.seek(struct.unpack("<I", f.read(4))[0])
        if f.read(4) != b"PE\0\0" or struct.unpack("<H", f.read(2))[0] != machine:
            raise ValueError(f"Expected Windows {arch} executable")
    extras = {}
    if install:
        worker = verify(install, False)
        extras["runtime/h3/" + worker.name] = worker.read_bytes()
        extras["runtime/h3/REVISION"] = (install / "REVISION").read_bytes()
        for path in (install / "share").rglob("*"):
            if path.is_file():
                extras["runtime/h3/" + path.relative_to(install).as_posix()] = path.read_bytes()
        media = install / "media"
        if media.is_dir() or os.environ.get("GITHUB_ACTIONS") == "true":
            # Never glob tools/ or ship an SDK, a driver, or a locally installed wheel.
            for name in WINDOWS_MEDIA:
                data = (media / name).read_bytes()
                if not data:
                    raise ValueError(f"Empty video component: {name}")
                if name.endswith((".exe", ".dll")):
                    offset = struct.unpack_from("<I", data, 0x3c)[0]
                    if data[:2] != b"MZ" or data[offset:offset+6] != b"PE\0\0\x64\x86":
                        raise ValueError(f"Expected Windows x64 media component: {name}")
                extras["tools/media/" + name] = data
            extras["ci/setup_vfx.py"] = (ROOT / "ci/setup_vfx.py").read_bytes()
            extras["docs/VIDEO.md"] = (ROOT / "docs/VIDEO.md").read_bytes()
            extras["docs/images/enhancement.png"] = (ROOT / "docs/images/enhancement.png").read_bytes()
    package = DIST / f"H3Studio-{VERSION}-windows-{arch}.zip"
    with zipfile.ZipFile(package, "w", compression=zipfile.ZIP_DEFLATED) as z:
        z.write(binary, f"{NAME}.exe")
        z.write(ROOT / "ci/README.txt", "README.txt")
        for name, data in extras.items():
            z.writestr(name, data)
        z.write(STUDIO / "vendor/embed-resource/LICENSE", "embed-resource-LICENSE.txt")
    with zipfile.ZipFile(package) as z:
        if z.testzip() or z.read(f"{NAME}.exe") != binary.read_bytes() or any(
            z.read(name) != data for name, data in extras.items()
        ):
            raise ValueError("Archive verification failed")
    return package


def mac_icon(folder, dest):
    icons = folder / "H3Studio.iconset"
    icons.mkdir()
    source = STUDIO / "icons/icon.png"
    for width in (16, 32, 128, 256):
        for scale in (1, 2):
            size = str(width * scale)
            suffix = "@2x" if scale == 2 else ""
            out = icons / f"icon_{width}x{width}{suffix}.png"
            run("sips", "-z", size, size, source, "--out", out)
    run("iconutil", "-c", "icns", icons, "-o", dest)


def mac_package(binary, install=None):
    run("lipo", binary, "-verify_arch", "arm64")
    package = DIST / f"H3Studio-{VERSION}-macos-arm64.dmg"
    with tempfile.TemporaryDirectory(dir=DIST) as workspace:
        tmp = Path(workspace)
        stage = tmp / "disk"
        app = stage / f"{NAME}.app"
        contents = app / "Contents"
        resources = contents / "Resources"
        executable = contents / "MacOS" / "h3-studio"
        executable.parent.mkdir(parents=True)
        resources.mkdir()
        shutil.copyfile(binary, executable)
        executable.chmod(0o755)
        if install:
            worker = verify(install, True)
            helper = contents / "Helpers" / worker.name
            helper.parent.mkdir()
            shutil.copyfile(worker, helper)
            helper.chmod(0o755)
            run("codesign", "--force", "--sign", "-", "--timestamp=none", helper)
            shutil.copytree(install / "share", resources / "h3/share")
            shutil.copyfile(install / "REVISION", resources / "h3/REVISION")
        mac_icon(tmp, resources / "H3Studio.icns")
        plist = contents / "Info.plist"
        plist.write_bytes(plistlib.dumps({
            "CFBundleName": NAME,
            "CFBundleDisplayName": NAME,
            "CFBundleIdentifier": CONFIG["identifier"],
            "CFBundleVersion": VERSION,
            "CFBundleShortVersionString": VERSION,
            "CFBundlePackageType": "APPL",
            "CFBundleExecutable": executable.name,
            "CFBundleIconFile": "H3Studio.icns",
            "LSMinimumSystemVersion": os.environ.get("MACOSX_DEPLOYMENT_TARGET", "11.0"),
            "NSHighResolutionCapable": True,
        }))
        run("plutil", "-lint", plist)
        run("codesign", "--force", "--sign", "-", "--timestamp=none", app)
        run("codesign", "--verify", "--strict", "--verbose=2", app)
        (stage / "Applications").symlink_to("/Applications")
        shutil.copyfile(ROOT / "ci/README.txt", stage / "README.txt")
        run("hdiutil", "create", "-ov", "-volname", NAME, "-srcfolder", stage,
            "-fs", "HFS+", "-format", "UDZO", package)
        run("hdiutil", "verify", package)
    return package


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("target", choices=[*WINDOWS, MAC])
    parser.add_argument("--bin-dir", type=Path, help="Override target-specific release directory")
    parser.add_argument("--engine-install", type=Path, help="CMake install tree built from ci/engine.lock")
    args = parser.parse_args()
    folder = args.bin_dir or STUDIO / "target" / args.target / "release"
    DIST.mkdir(exist_ok=True)
    if args.target == MAC:
        package = mac_package(folder / "h3-studio", args.engine_install)
    else:
        package = windows_package(folder / "h3-studio.exe", *WINDOWS[args.target], args.engine_install)
    sha = hashlib.sha256(package.read_bytes()).hexdigest()
    print(sha, package.name)
    if "GITHUB_STEP_SUMMARY" in os.environ:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(f"### {package.name}\n\nSHA-256 `{sha}`\n")


if __name__ == "__main__":
    main()
