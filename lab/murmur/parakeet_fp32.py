"""Run Parakeet's half-precision encoder in full precision.

On the RTX 5070 Laptop the fp16 encoder gives no usable output through onnxruntime's CUDA
code, although the same file works on the CPU. This changes every fp16 number and cast in
the encoder to fp32, so the maths is full precision (the weights keep their fp16 accuracy).

usage: parakeet_fp32.py FP16_DIR OUT_DIR
"""
import os
import shutil
import sys

import numpy as np
import onnx

from onnx import TensorProto, numpy_helper

src, out = sys.argv[1:3]
os.makedirs(out, exist_ok=True)
model = onnx.load(os.path.join(src, "encoder.fp16.onnx"))
changed = 0


def widen(tensor):
    global changed
    if tensor.data_type == TensorProto.FLOAT16:
        name = tensor.name
        array = numpy_helper.to_array(tensor).astype(np.float32)
        tensor.CopyFrom(numpy_helper.from_array(array, name))
        changed += 1


def visit(graph):
    for tensor in graph.initializer:
        widen(tensor)
    for value in [*graph.input, *graph.output, *graph.value_info]:
        if value.type.tensor_type.elem_type == TensorProto.FLOAT16:
            value.type.tensor_type.elem_type = TensorProto.FLOAT
    for node in graph.node:
        for a in node.attribute:
            if a.type == onnx.AttributeProto.TENSOR:
                widen(a.t)
            elif a.type == onnx.AttributeProto.GRAPH:
                visit(a.g)
            elif a.name in ("to", "dtype") and a.i == TensorProto.FLOAT16:
                a.i = TensorProto.FLOAT


visit(model.graph)
onnx.save(
    model,
    os.path.join(out, "encoder.onnx"),
    save_as_external_data=True,
    location="encoder.weights",
)
for file in ("decoder.fp16.onnx", "joiner.fp16.onnx", "tokens.txt"):
    shutil.copy(os.path.join(src, file), out)
print("numbers widened:", changed)
