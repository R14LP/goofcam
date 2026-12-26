"""Converts the MediaPipe TFLite models used by this project to ONNX.

usage: python tflite2onnx.py in.tflite out.onnx
Only the operators found in those models are supported. Float16 weights stay float16
in the file (a Cast is constant-folded when the session loads).
"""
import struct
import sys

import numpy as np
import onnx
import tflite
from onnx import TensorProto, helper, numpy_helper

OPS = {v: k for k, v in vars(tflite.BuiltinOperator).items() if isinstance(v, int)}
DTYPES = {tflite.TensorType.FLOAT32: np.float32, tflite.TensorType.FLOAT16: np.float16,
          tflite.TensorType.INT32: np.int32, tflite.TensorType.INT64: np.int64}


class Converter:
    def __init__(self, path):
        self.model = tflite.Model.GetRootAsModel(open(path, "rb").read(), 0)
        self.g = self.model.Subgraphs(0)
        self.nodes, self.inits, self.emitted, self.n = [], [], set(), 0
        self.alias = {}

    def shape(self, i):
        s = self.g.Tensors(i).ShapeAsNumpy()
        return [] if isinstance(s, int) else [int(x) for x in s]

    def const(self, i):
        t = self.g.Tensors(i)
        b = self.model.Buffers(t.Buffer())
        if b.DataLength() == 0:
            return None
        return np.frombuffer(b.DataAsNumpy().tobytes(), DTYPES[t.Type()]).reshape(self.shape(i))

    def value(self, i):
        """Constant value, looking through DEQUANTIZE."""
        return self.alias[i] if i in self.alias else self.const(i)

    def init(self, arr, hint="c"):
        self.n += 1
        name = f"{hint}_{self.n}"
        self.inits.append(numpy_helper.from_array(np.ascontiguousarray(arr), name))
        return name

    def weight(self, arr):
        name = self.init(arr, "w")
        return self.add("Cast", [name], to=TensorProto.FLOAT) if arr.dtype == np.float16 else name

    def ref(self, i):
        v = self.value(i)
        return f"t{i}" if v is None else self.weight(v)

    def add(self, op, inputs, out=None, **attrs):
        self.n += 1
        out = out or f"n_{self.n}"
        self.nodes.append(helper.make_node(op, inputs, [out], name=f"{op}_{self.n}", **attrs))
        return out

    def activation(self, x, act, out):
        A = tflite.ActivationFunctionType
        if act == A.NONE:
            return self.add("Identity", [x], out)
        if act == A.RELU:
            return self.add("Relu", [x], out)
        if act == A.RELU6:
            return self.add("Clip", [x, self.init(np.float32(0)), self.init(np.float32(6))], out)
        raise NotImplementedError(f"activation {act}")

    @staticmethod
    def pads(padding, size, kernel, stride, dilation=(1, 1)):
        if padding == tflite.Padding.VALID:
            return [0, 0, 0, 0]
        lo, hi = [], []
        for s, k, st, d in zip(size, kernel, stride, dilation):
            total = max((-(-s // st) - 1) * st + (k - 1) * d + 1 - s, 0)
            lo.append(total // 2)
            hi.append(total - total // 2)
        return lo + hi

    def options(self, op, cls):
        o = cls()
        t = op.BuiltinOptions()
        if t is None:
            return None
        o.Init(t.Bytes, t.Pos)
        return o

    def nchw(self, x):
        return self.add("Transpose", [x], perm=[0, 3, 1, 2])

    def nhwc(self, x, out=None):
        return self.add("Transpose", [x], out, perm=[0, 2, 3, 1])

    def convert(self):
        for k in range(self.g.OperatorsLength()):
            op = self.g.Operators(k)
            code = self.model.OperatorCodes(op.OpcodeIndex())
            name = OPS[max(code.BuiltinCode(), code.DeprecatedBuiltinCode())]
            if name == "CUSTOM":
                name = code.CustomCode().decode()
            i = [int(x) for x in op.InputsAsNumpy()]
            o = int(op.OutputsAsNumpy()[0])
            getattr(self, "op_" + name.lower())(op, i, o, f"t{o}")

        def info(i, prefix):
            return helper.make_tensor_value_info(prefix, TensorProto.FLOAT, self.shape(i))
        ins = [info(int(i), f"t{int(i)}") for i in self.g.InputsAsNumpy()]
        outs = [info(int(i), f"t{int(i)}") for i in self.g.OutputsAsNumpy()]
        ren = {f"t{int(i)}": "input" for i in self.g.InputsAsNumpy()}
        ren.update({f"t{int(i)}": f"output{j}" for j, i in enumerate(self.g.OutputsAsNumpy())})
        for v in ins + outs:
            v.name = ren[v.name]
        for n in self.nodes:
            for j, x in enumerate(n.input):
                n.input[j] = ren.get(x, x)
            for j, x in enumerate(n.output):
                n.output[j] = ren.get(x, x)
        graph = helper.make_graph(self.nodes, "model", ins, outs, self.inits)
        m = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 17)], ir_version=8)
        onnx.checker.check_model(m, full_check=True)
        return m

    # --- operators ---
    def op_dequantize(self, op, i, o, out):
        v = self.const(i[0])
        assert v is not None and v.dtype == np.float16, "only float16 constants"
        self.alias[o] = v

    def _conv(self, op, i, out, depthwise):
        opt = self.options(op, tflite.DepthwiseConv2DOptions if depthwise else tflite.Conv2DOptions)
        w = self.value(i[1])
        # TFLite: OHWI, depthwise 1HWO. ONNX: OIHW.
        w = w.transpose(3, 0, 1, 2) if depthwise else w.transpose(0, 3, 1, 2)
        size = self.shape(i[0])
        stride, dil = (opt.StrideH(), opt.StrideW()), (opt.DilationHFactor(), opt.DilationWFactor())
        inputs = [self.nchw(self.ref(i[0])), self.weight(w)]
        if len(i) > 2 and i[2] >= 0:
            inputs.append(self.weight(self.value(i[2])))
        x = self.add("Conv", inputs, strides=stride, dilations=dil, kernel_shape=w.shape[2:],
                     group=size[3] if depthwise else 1,
                     pads=self.pads(opt.Padding(), size[1:3], w.shape[2:], stride, dil))
        self.activation(self.nhwc(x), opt.FusedActivationFunction(), out)

    def op_conv_2d(self, op, i, o, out):
        self._conv(op, i, out, False)

    def op_depthwise_conv_2d(self, op, i, o, out):
        self._conv(op, i, out, True)

    def op_convolution2dtransposebias(self, op, i, o, out):
        padding, sw, sh = struct.unpack("<iii", op.CustomOptionsAsNumpy().tobytes()[:12])
        w = self.value(i[1])  # O H W I
        k = w.shape[1:3]
        ishape, oshape = self.shape(i[0]), self.shape(o)
        total = [max((ishape[1 + d] - 1) * s + k[d] - oshape[1 + d], 0) for d, s in enumerate((sh, sw))]
        lo = [t // 2 for t in total]
        x = self.add("ConvTranspose", [self.nchw(self.ref(i[0])), self.weight(w.transpose(3, 0, 1, 2)),
                                       self.weight(self.value(i[2]))],
                     strides=(sh, sw), kernel_shape=k, pads=lo + [t - l for t, l in zip(total, lo)])
        self.nhwc(x, out)

    def op_max_pool_2d(self, op, i, o, out):
        opt = self.options(op, tflite.Pool2DOptions)
        k, s = (opt.FilterHeight(), opt.FilterWidth()), (opt.StrideH(), opt.StrideW())
        x = self.add("MaxPool", [self.nchw(self.ref(i[0]))], kernel_shape=k, strides=s,
                     pads=self.pads(opt.Padding(), self.shape(i[0])[1:3], k, s))
        self.activation(self.nhwc(x), opt.FusedActivationFunction(), out)

    def op_pad(self, op, i, o, out):
        p = self.value(i[1]).astype(np.int64)
        self.add("Pad", [self.ref(i[0]), self.init(np.concatenate([p[:, 0], p[:, 1]]))], out)

    def op_prelu(self, op, i, o, out):
        self.add("PRelu", [self.ref(i[0]), self.ref(i[1])], out)

    def op_reshape(self, op, i, o, out):
        self.add("Reshape", [self.ref(i[0]), self.init(np.array(self.shape(o), np.int64))], out)

    def op_concatenation(self, op, i, o, out):
        opt = self.options(op, tflite.ConcatenationOptions)
        self.activation(self.add("Concat", [self.ref(x) for x in i], axis=opt.Axis()),
                        opt.FusedActivationFunction(), out)

    def _binary(self, onnx_op, op, i, out, cls):
        opt = self.options(op, cls)
        x = self.add(onnx_op, [self.ref(i[0]), self.ref(i[1])])
        self.activation(x, opt.FusedActivationFunction() if opt else 0, out)

    def op_add(self, op, i, o, out):
        self._binary("Add", op, i, out, tflite.AddOptions)

    def op_sub(self, op, i, o, out):
        self._binary("Sub", op, i, out, tflite.SubOptions)

    def op_mul(self, op, i, o, out):
        self._binary("Mul", op, i, out, tflite.MulOptions)

    def op_div(self, op, i, o, out):
        self._binary("Div", op, i, out, tflite.DivOptions)

    def op_squared_difference(self, op, i, o, out):
        d = self.add("Sub", [self.ref(i[0]), self.ref(i[1])])
        self.add("Mul", [d, d], out)

    def _unary(self, onnx_op, i, out):
        self.add(onnx_op, [self.ref(i[0])], out)

    def op_relu(self, op, i, o, out):
        self._unary("Relu", i, out)

    def op_logistic(self, op, i, o, out):
        self._unary("Sigmoid", i, out)

    def op_hard_swish(self, op, i, o, out):
        self._unary("HardSwish", i, out)

    def op_neg(self, op, i, o, out):
        self._unary("Neg", i, out)

    def op_sqrt(self, op, i, o, out):
        self._unary("Sqrt", i, out)

    def op_rsqrt(self, op, i, o, out):
        self.add("Reciprocal", [self.add("Sqrt", [self.ref(i[0])])], out)

    def op_transpose(self, op, i, o, out):
        self.add("Transpose", [self.ref(i[0])], out, perm=[int(x) for x in self.value(i[1])])

    def _reducer(self, op):
        return self.options(op, tflite.ReducerOptions).KeepDims()

    def op_mean(self, op, i, o, out):
        axes = [int(x) for x in np.atleast_1d(self.value(i[1]))]
        self.add("ReduceMean", [self.ref(i[0])], out, axes=axes, keepdims=int(self._reducer(op)))

    def op_sum(self, op, i, o, out):
        axes = np.atleast_1d(self.value(i[1])).astype(np.int64)
        self.add("ReduceSum", [self.ref(i[0]), self.init(axes)], out, keepdims=int(self._reducer(op)))

    def op_strided_slice(self, op, i, o, out):
        opt = self.options(op, tflite.StridedSliceOptions)
        assert opt.EllipsisMask() == 0 and opt.NewAxisMask() == 0
        begin, end, step = (self.value(x).astype(np.int64).copy() for x in i[1:4])
        for a in range(len(begin)):
            if opt.BeginMask() >> a & 1:
                begin[a] = 0
            if opt.EndMask() >> a & 1:
                end[a] = np.iinfo(np.int64).max
            if opt.ShrinkAxisMask() >> a & 1:
                end[a] = begin[a] + 1 if begin[a] != -1 else np.iinfo(np.int64).max
        x = self.add("Slice", [self.ref(i[0]), self.init(begin), self.init(end),
                               self.init(np.arange(len(begin), dtype=np.int64)), self.init(step)])
        self.add("Reshape", [x, self.init(np.array(self.shape(o), np.int64))], out)

    def op_resize_bilinear(self, op, i, o, out):
        opt = self.options(op, tflite.ResizeBilinearOptions)
        mode = "align_corners" if opt.AlignCorners() else "half_pixel" if opt.HalfPixelCenters() else "asymmetric"
        s = self.shape(o)
        x = self.add("Resize", [self.nchw(self.ref(i[0])), "", "", self.init(np.array([s[0], s[3], s[1], s[2]], np.int64))],
                     mode="linear", coordinate_transformation_mode=mode)
        self.nhwc(x, out)


if __name__ == "__main__":
    onnx.save(Converter(sys.argv[1]).convert(), sys.argv[2])
