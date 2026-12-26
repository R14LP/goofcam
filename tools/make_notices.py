"""Writes the licence texts of everything we ship into one file. usage: make_notices.py out.txt"""
import json
import subprocess
import sys
from pathlib import Path

meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc"]))
tree = subprocess.check_output(["cargo", "tree", "-p", "goofcam", "-p", "goofcam-editor", "-e", "normal", "--prefix", "none", "--format", "{p}", "--target", "x86_64-pc-windows-msvc"], text=True)
used = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
texts, lines, missing = {}, [], []
for p in sorted(meta["packages"], key=lambda p: p["name"]):
    if (p["name"], "v" + p["version"]) not in used or p["name"] in ("goofcam", "goofcam-editor"):
        continue
    lines.append(f'{p["name"]} {p["version"]}  ({p["license"]})  {p["repository"] or ""}')
    folder = Path(p["manifest_path"]).parent
    folders = [folder, folder.parent.parent] if "vendor" in folder.parts else [folder]
    found = [f for d in folders for f in d.rglob("*") if f.is_file() and len(f.relative_to(d).parts) <= 2 and any(k in f.name.upper() for k in ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UFL", "OFL")) and f.suffix.lower() in ("", ".md", ".txt")]
    if not found:
        missing.append(p["name"])
    for f in found:
        t = f.read_text(encoding="utf-8", errors="replace").strip()
        texts.setdefault(t, set()).add(p["name"])
extra = """Also included:
- Face detection, face landmark, expression and person segmentation models from MediaPipe.
  Copyright Google LLC, Apache License 2.0, converted to the ONNX format. https://ai.google.dev/edge/mediapipe
- egui, egui-winit, epaint, emath, ecolor. Copyright (c) 2018-2021 Emil Ernerfeldt, MIT License. https://github.com/emilk/egui
- hex-slice. Copyright (c) Ceri Storey, MIT License. https://github.com/cstorey/hex-slice
- accesskit, profiling, retina, mp4ra-rust: MIT or Apache License 2.0, used under the Apache License 2.0 reproduced below.
- ONNX Runtime. Copyright (c) Microsoft Corporation, MIT License. https://github.com/microsoft/onnxruntime
- Microsoft Visual C++ runtime files, redistributed under the Visual Studio licence terms.
"""
out = "Goofcam uses the following open source software.\n\n" + "\n".join(lines) + "\n\n" + extra
for t, names in texts.items():
    out += "\n\n" + "=" * 78 + "\nApplies to: " + ", ".join(sorted(names)) + "\n" + "=" * 78 + "\n\n" + t + "\n"
Path(sys.argv[1]).write_text(out, encoding="utf-8")
print(len(lines), "packages,", len(texts), "texts; no text in package:", ", ".join(missing) or "none")
from collections import Counter
print(Counter(l.split("(")[1].split(")")[0] for l in lines))
