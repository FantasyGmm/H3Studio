"""Check the Windows release components on an x64 host without a GPU SDK."""
import ctypes
from pathlib import Path
import subprocess
import sys
from media import FILES

directory = Path(sys.argv[1]).resolve()
for name in FILES:
    if not (directory / name).stat().st_size:
        raise ValueError(f"Empty file: {name}")
for worker in ("h3-vfx.exe", "h3-vpl.exe"):
    result = subprocess.run([directory / worker], input=b"", capture_output=True, timeout=10)
    if result.returncode != 1 or b"H3_ERROR" not in result.stderr:
        raise ValueError(f"Unexpected worker response: {worker}, {result.returncode}")

dll = ctypes.CDLL(str(directory / "libvpl.dll"))
for name in (
    "MFXLoad", "MFXUnload", "MFXEnumImplementations", "MFXDispReleaseImplDescription",
    "MFXCreateSession", "MFXClose", "MFXVideoVPP_Query", "MFXVideoVPP_QueryIOSurf",
    "MFXVideoVPP_Init", "MFXVideoVPP_RunFrameVPPAsync", "MFXVideoCORE_SyncOperation",
    "MFXVideoVPP_Close",
):
    getattr(dll, name)
print("Verified both Windows workers and Intel VPL dispatcher")
