# PyInstaller spec for the slim monty binary. The language core is
# stdlib-only; heavy media libraries live in the worker venv that
# `monty setup` builds, so they are excluded here on purpose.

a = Analysis(
    ["entry.py"],
    pathex=[".."],
    datas=[
        ("../monty/providers/worker.py", "."),
        ("../sys", "sys"),
        ("../math", "math"),
        ("../chroma", "chroma"),
        ("../web", "web"),
        ("../robot", "robot"),
    ],
    excludes=[
        "torch", "torchvision", "ultralytics", "open_clip", "open_clip_torch",
        "PIL", "ocrmac", "mlx", "mlx_whisper", "pygls", "lsprotocol", "mcp",
        "numpy", "cv2", "pytest",
    ],
)
pyz = PYZ(a.pure)
exe = EXE(
    pyz,
    a.scripts,
    a.binaries,
    a.datas,
    name="monty",
    console=True,
    upx=False,
)
