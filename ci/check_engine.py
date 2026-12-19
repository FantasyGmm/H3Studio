"""Check an engine install before caching and again before packaging."""
import hashlib
import os
import platform
import struct
import subprocess
import sys
from pathlib import Path


def verify(folder, mac):
    sha = (Path(__file__).with_name("engine.lock")).read_text().strip()
    patch = Path(__file__).with_name("engine-native.patch").read_bytes()
    patch_id = hashlib.sha1(f"blob {len(patch)}\0".encode() + patch).hexdigest()
    if (folder / "REVISION").read_text().splitlines() != [sha, f"native {patch_id}"]:
        raise ValueError("Engine revision does not match ci/engine.lock")
    binary = folder / "bin" / ("h3-ncnn-vulkan" if mac else "h3-ncnn-vulkan.exe")
    if not (folder / "share/doc/h3-ncnn-vulkan/LICENSE").is_file():
        raise ValueError("Engine license missing")
    if not (folder / "share/licenses/h3-ncnn-vulkan/ncnn-LICENSE.txt").is_file():
        raise ValueError("ncnn license missing")
    if mac:
        binary.chmod(0o755)
        subprocess.run(["lipo", binary, "-verify_arch", "arm64"], check=True)
    else:
        with binary.open("rb") as file:
            file.seek(0x3c)
            file.seek(struct.unpack("<I", file.read(4))[0])
            if file.read(6) != b"PE\0\0\x64\x86":
                raise ValueError("This package needs the Windows x64 worker")
    if not mac or platform.machine() == "arm64":
        help_text = subprocess.check_output([binary, "-h"], stderr=subprocess.STDOUT, timeout=20)
        flags = set(help_text.decode().split())
        required = set("--serve --strict-vram --draft-scale --draft-steps --sparse-attn --md-window --md-overlap --md-blend --preview-dir --latent-upscaler --upscale-size --upscale-scale".split())
        if b"max 345" not in help_text or b"--checkpoint-dir" in help_text:
            raise ValueError("Unexpected frame limits or window extensions")
        if required - flags:
            raise ValueError(f"Missing engine features {required - flags}")
        response = subprocess.run([binary, "--serve"], input=b"RUN 1\n--invalid\nQUIT\n",
                                  capture_output=True, timeout=20, check=True).stdout.splitlines()
        if len(response) != 2 or response[0] != b"H3_SERVE_READY" or not response[1].startswith(b"H3_SERVE_ERR"):
            raise ValueError("Invalid worker handshake")
    digest = hashlib.sha256(binary.read_bytes()).hexdigest()
    print(f"Verified {binary.name} at {sha}, SHA-256 {digest}")
    return binary


if __name__ == "__main__":
    verify(Path(sys.argv[1]).resolve(), os.environ.get("RUNNER_OS") == "macOS")
