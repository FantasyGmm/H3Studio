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

ROOT = Path(__file__).resolve().parents[1]
STUDIO = ROOT / "studio"
CONFIG = json.loads((STUDIO / "tauri.conf.json").read_text(encoding="utf-8"))
NAME = CONFIG["productName"]
VERSION = CONFIG["version"]
DIST = ROOT / "dist"
WINDOWS = {"i686-pc-windows-msvc": ("x86", 0x14C), "x86_64-pc-windows-msvc": ("x64", 0x8664)}
MAC = "aarch64-apple-darwin"
KIT_MANIFEST = "392ef9905c1d1bdee2e5057f08e99723deb78ef20c7c9a96da62bdbb0c3497fd"


def engine_files(kit):
    """Only include the audited x64 kit. Never walk a runtime or user folder."""
    manifest = (kit / "SHA256SUMS").read_bytes()
    if hashlib.sha256(manifest).hexdigest() != KIT_MANIFEST:
        raise ValueError("Expected the original BF16 extension kit manifest")
    files = {"engine/SHA256SUMS": manifest}
    for entry in manifest.decode("utf-8").splitlines():
        expected, path = entry.split("  ", 1)
        path = path.replace("\\", "/")
        data = (kit / path).read_bytes()
        if hashlib.sha256(data).hexdigest() != expected.lower():
            raise ValueError(f"Engine kit verification failed for {path}")
        files[f"engine/{path}"] = data
    return files


def run(*args):
    subprocess.run(args, check=True)


def windows_package(binary, arch, machine, kit=None, install=None):
    with binary.open("rb") as f:
        if f.read(2) != b"MZ":
            raise ValueError("Missing DOS header")
        f.seek(0x3C)
        f.seek(struct.unpack("<I", f.read(4))[0])
        if f.read(4) != b"PE\0\0" or struct.unpack("<H", f.read(2))[0] != machine:
            raise ValueError(f"Expected Windows {arch} executable")
    extras = engine_files(kit) if kit else {}
    if install:
        worker = verify(install, False)
        extras["runtime/h3/" + worker.name] = worker.read_bytes()
        extras["runtime/h3/REVISION"] = (install / "REVISION").read_bytes()
        for path in (install / "share").rglob("*"):
            if path.is_file():
                extras["runtime/h3/" + path.relative_to(install).as_posix()] = path.read_bytes()
    suffix = "-BF16" if kit else ""
    package = DIST / f"H3Studio-{VERSION}-windows-{arch}{suffix}.zip"
    with zipfile.ZipFile(package, "w", compression=zipfile.ZIP_DEFLATED) as z:
        z.write(binary, f"{NAME}.exe")
        z.write(ROOT / ("ci/README-BF16.txt" if kit else "ci/README.txt"), "README.txt")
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
    engine = parser.add_mutually_exclusive_group()
    engine.add_argument("--engine-kit", type=Path, help="Verified local BF16 kit for a separate x64 ZIP")
    engine.add_argument("--engine-install", type=Path, help="CMake install tree built from ci/engine.lock")
    args = parser.parse_args()
    if args.engine_kit and args.target != "x86_64-pc-windows-msvc":
        parser.error("The optional engine kit is for Windows x64 only")
    folder = args.bin_dir or STUDIO / "target" / args.target / "release"
    DIST.mkdir(exist_ok=True)
    if args.target == MAC:
        package = mac_package(folder / "h3-studio", args.engine_install)
    else:
        package = windows_package(folder / "h3-studio.exe", *WINDOWS[args.target],
                                  kit=args.engine_kit, install=args.engine_install)
    sha = hashlib.sha256(package.read_bytes()).hexdigest()
    print(sha, package.name)
    if "GITHUB_STEP_SUMMARY" in os.environ:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(f"### {package.name}\n\nSHA-256 `{sha}`\n")


if __name__ == "__main__":
    main()
