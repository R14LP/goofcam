"""Compares converted ONNX models with the original TFLite files. usage: verify_models.py tflite_dir onnx_dir"""
import statistics as st
import sys
import time
from pathlib import Path

import numpy as np
import onnxruntime as ort
from ai_edge_litert.interpreter import Interpreter

rng = np.random.default_rng(1)
bad = False
for f in sorted(Path(sys.argv[2]).glob("*.onnx")):
    it = Interpreter(str(Path(sys.argv[1]) / (f.stem + ".tflite")))
    it.allocate_tensors()
    d = it.get_input_details()[0]
    worst = 0.0
    so = ort.SessionOptions()
    so.intra_op_num_threads = 2
    so.add_session_config_entry("session.intra_op.allow_spinning", "0")
    s = ort.InferenceSession(str(f), so, providers=["CPUExecutionProvider"])
    for _ in range(5):
        x = rng.random(d["shape"], np.float32)
        if x.ndim == 4:  # smooth, image-like input
            x = np.repeat(np.repeat(x[:, ::16, ::16], 16, 1), 16, 2)
        else:
            x *= 500
        it.set_tensor(d["index"], x)
        it.invoke()
        for a, b in zip([it.get_tensor(o["index"]) for o in it.get_output_details()], s.run(None, {"input": x})):
            worst = max(worst, float(np.abs(a - b).max() / max(1.0, np.abs(a).max())))
    t = []
    for _ in range(150):
        a = time.perf_counter()
        s.run(None, {"input": x})
        t.append((time.perf_counter() - a) * 1e3)
    ok = worst < 1e-3
    bad |= not ok
    print(f"{'OK ' if ok else 'BAD'} {f.stem}: rel err {worst:.1e}, median {st.median(t):.2f} ms (2 threads)")
sys.exit(bad)
