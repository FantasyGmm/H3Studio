"""Build Windows x64 video workers and the MIT Intel VPL dispatcher with UCRT64."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[1]
VPL = "libvpl-2.17.0"
URL = "https://codeload.github.com/intel/libvpl/zip/refs/tags/v2.17.0"
SHA = "980d9f3f1dbecc7cbc28b0ff0c0647f925cbaf72844c85515b69b89e9603c35d"
FILES = ("h3-vfx.exe", "h3-vpl.exe", "libvpl.dll", "Intel-VPL-LICENSE.txt")


def build(out, archive):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        directory = Path(tmp)
        if not archive:
            archive = directory / "vpl.zip"
            with urllib.request.urlopen(URL, timeout=90) as response, archive.open("wb") as f:
                shutil.copyfileobj(response, f)
        with archive.open("rb") as f:
            if hashlib.sha256(f.read()).hexdigest() != SHA:
                raise ValueError("Unexpected Intel VPL archive SHA-256")
            with zipfile.ZipFile(f) as z:
                z.extractall(directory)
        src = directory / VPL
        build_dir = directory / "dispatcher"
        # Include Win32 before VPL defines its MinGW compatibility macros.
        subprocess.run(["cmake", "-G", "Ninja", "-S", src, "-B", build_dir,
                        "-DCMAKE_BUILD_TYPE=Release", "-DCMAKE_RC_COMPILER=windres",
                        "-DCMAKE_CXX_FLAGS=-include windows.h", "-DCMAKE_SHARED_LINKER_FLAGS=-static -s",
                        "-DBUILD_SHARED_LIBS=ON", "-DBUILD_TESTS=OFF", "-DBUILD_EXAMPLES=OFF",
                        "-DBUILD_EXPERIMENTAL=OFF"], check=True)
        subprocess.run(["cmake", "--build", build_dir, "--target", "VPL", "--parallel",
                        os.environ.get("CMAKE_BUILD_PARALLEL_LEVEL", "2")], check=True)
        shutil.copyfile(build_dir / "libvpl.dll", directory / "libvpl.dll")
        shutil.copyfile(src / "LICENSE", directory / "Intel-VPL-LICENSE.txt")
        for name in ["vfx", "vpl"]:
            binary = directory / f"h3-{name}.exe"
            cmd = ["g++", "-std=c++17", "-O2", "-static", "-s", "-Wall", "-Wextra",
                   "-Wno-cast-function-type", str(ROOT / "native" / f"{name}.cpp")]
            if name == "vpl":
                cmd += ["-I", str(src / "api"), "-ldxgi"]
            subprocess.run([*cmd, "-o", binary], check=True)
        for name in FILES:
            path = directory / name
            if name.endswith((".dll", ".exe")):
                imports = subprocess.check_output(["objdump", "-p", path]).lower()
                if any(s in imports for s in (b"libwinpthread-", b"libstdc++-", b"libgcc_s_")):
                    raise ValueError(f"Unexpected MinGW runtime dependency in {name}")
            path.replace(out / name)
            print(name, hashlib.sha256((out / name).read_bytes()).hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("--vpl-archive", type=Path)
    args = parser.parse_args()
    build(args.out.resolve(), args.vpl_archive)
