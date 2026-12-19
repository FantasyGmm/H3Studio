"""Install the optional Windows VFX DLLs locally. No Python runtime is needed by Studio."""
import argparse
import hashlib
from pathlib import Path
import shutil
import tempfile
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[1]
URL = "https://pypi.nvidia.com/nvidia-vfx/nvidia_vfx-0.2.1.0-cp312-abi3-win_amd64.whl"
SHA256 = "2170cb0ae71e6bfe8524b7945dd21c6a81dbb3cb9292daa803cda2cb38b2f69d"
INFO = "nvidia_vfx-0.2.1.0.dist-info"


def install(archive, root):
    tools = root / "tools"
    tools.mkdir(exist_ok=True, parents=True)
    target = tools / "vfx"
    if target.exists():
        raise FileExistsError(f"Preserving existing installation: {target}")
    with tempfile.TemporaryDirectory(dir=tools) as tmp:
        base = Path(tmp)
        if archive is None:
            archive = base / "vfx.whl"
            with urllib.request.urlopen(URL, timeout=180) as src, archive.open("wb") as out:
                shutil.copyfileobj(src, out)
        digest = hashlib.sha256()
        with archive.open("rb") as f:
            for chunk in iter(lambda: f.read(1024 * 1024), b""):
                digest.update(chunk)
            if digest.hexdigest() != SHA256:
                raise ValueError("Unexpected NVIDIA VFX archive SHA-256")
            stage = base / "install"
            with zipfile.ZipFile(f) as z:
                for name in z.namelist():
                    if name.startswith(("nvvfx/libs/", INFO + "/licenses/")) or name == INFO + "/METADATA":
                        z.extract(name, stage)
            if not (stage / "nvvfx/libs/NVVideoEffects.dll").is_file():
                raise ValueError("Missing VFX runtime")
            stage.rename(target)
    print(target)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    source = cli.add_mutually_exclusive_group(required=True)
    source.add_argument("--archive", type=Path, help="Local copy of the pinned NVIDIA VFX wheel")
    source.add_argument("--download", action="store_true", help="Fetch from NVIDIA after reviewing its terms")
    cli.add_argument("--root", type=Path, default=ROOT, help="H3 Studio folder")
    args = cli.parse_args()
    if args.archive is not None and not args.archive.is_file():
        cli.error(f"Archive not found: {args.archive}")
    install(args.archive, args.root.resolve())
