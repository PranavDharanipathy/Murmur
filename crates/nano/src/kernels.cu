// The speech engine's kernels.
//
// Every matrix is stored as tiles of 16 x 16 bfloat16 numbers, in the order in which the 32
// threads of a warp hold them for the tensor cores. Thread t has g = t / 4 and q = t % 4, and
// its four words hold, each with columns 2q and 2q + 1 of a tile's half:
//     w0: row g, left half      w1: row g + 8, left half
//     w2: row g, right half     w3: row g + 8, right half
// So a tile is one read of 512 bytes, fits either side of a product, and a product's result
// is a tile again. A product is always rows of A times rows of B: C[m][n] = sum A[m][k] B[n][k].
//
// Numbers are rounded to bfloat16 where the original model does, to give the same text.

#pragma nv_diag_suppress 128 // loops over nothing in some shapes

typedef unsigned int u32;
typedef unsigned short u16;
typedef unsigned long long u64;
#define FN __device__ __forceinline__
#define KERNEL extern "C" __global__ void

FN float bits(u32 w) { return __uint_as_float(w); }
FN float low(u32 w) { return bits(w << 16); }
FN float high(u32 w) { return bits(w & 0xffff0000u); }

FN u32 round16(float x) {
    u32 b = __float_as_uint(x);
    return (b + 0x7fff + ((b >> 16) & 1)) >> 16;
}
FN float rounded(float x) { return bits(round16(x) << 16); }
FN u32 pack(float a, float b) { return round16(a) | round16(b) << 16; }
FN float silu(float x) { return x / (1.0f + expf(-x)); }

// Frames of one phrase: of the sound, and after each filter that halves them.
struct Counts {
    int sound, half, quarter, heard;
};

FN u32 word(const uint4 &x, int i) { return i == 0 ? x.x : i == 1 ? x.y : i == 2 ? x.z : x.w; }

// 16 rows of A times 8 rows of B over 16 columns, added to c.
FN void mma(float *c, const uint4 &a, u32 b0, u32 b1) {
    asm("mma.sync.aligned.m16n8k16.row.col.f32.bf16.bf16.f32 "
        "{%0,%1,%2,%3}, {%4,%5,%6,%7}, {%8,%9}, {%0,%1,%2,%3};"
        : "+f"(c[0]), "+f"(c[1]), "+f"(c[2]), "+f"(c[3])
        : "r"(a.x), "r"(a.y), "r"(a.z), "r"(a.w), "r"(b0), "r"(b1));
}

// One tile of A times one tile of B: c[0] gets B's rows 0 to 7, c[1] rows 8 to 15.
FN void tile_product(float (*c)[4], const uint4 &a, const uint4 &b) {
    mma(c[0], a, b.x, b.z);
    mma(c[1], a, b.y, b.w);
}

FN uint4 tile_of(const float (*c)[4]) {
    return make_uint4(pack(c[0][0], c[0][1]), pack(c[0][2], c[0][3]), pack(c[1][0], c[1][1]),
                      pack(c[1][2], c[1][3]));
}

// Where a word lies: tile, row in the tile, column / 8, and q.
FN int word_at(int tile, int row, int half, int q) {
    return (tile * 32 + (row & 7) * 4 + q) * 4 + (row >> 3) + 2 * half;
}

FN float row_sum(float x) { // over the four threads that share rows
    x += __shfl_xor_sync(0xffffffffu, x, 1);
    return x + __shfl_xor_sync(0xffffffffu, x, 2);
}

// ---- Products. A block makes MB x NB tiles, and its KS warps share the columns of A and B: one
// warp alone would mostly wait for the memory.

template <int MB, int NB, int KS> struct Parts {
    float c[KS][MB * 2 * NB * 4][32];
    float s[KS][2 * MB][32];
};

struct Place { // which tiles this block makes
    int m, n;
    FN Place(int MB, int NB, int mt) {
        int rows = (mt + MB - 1) / MB;
        m = blockIdx.x % rows * MB;
        n = blockIdx.x / rows * NB;
    }
};

FN float square(u32 w) { return low(w) * low(w) + high(w) * high(w); }

// c = A B'. With `weight`, the rows of A are first scaled to unit mean square, then by `weight`.
// Only warp 0 returns true, with the result in c. P tiles are always on their way while others
// are multiplied.
template <int P, int MB, int NB, int KS>
FN bool product(Parts<MB, NB, KS> &part, float (&c)[MB][2 * NB][4], const uint4 *A, const uint4 *B,
                Place at, int mt, int nt, int kt, const float *weight = nullptr, float eps = 0) {
    int t = threadIdx.x & 31, warp = threadIdx.x >> 5, q = t & 3;
    int k0 = kt * warp / KS, k1 = kt * (warp + 1) / KS;
    float s[2 * MB];
    if (weight) {
        for (int i = 0; i < 2 * MB; i++) s[i] = 0;
        for (int k = k0; k < k1; k++)
#pragma unroll
            for (int i = 0; i < MB; i++)
                if (at.m + i < mt) {
                    uint4 v = A[((at.m + i) * kt + k) * 32 + t];
                    s[2 * i] += square(v.x) + square(v.z), s[2 * i + 1] += square(v.y) + square(v.w);
                }
        for (int i = 0; i < 2 * MB; i++) part.s[warp][i][t] = row_sum(s[i]);
        __syncthreads();
        for (int i = 0; i < 2 * MB; i++) {
            float x = 0;
            for (int w = 0; w < KS; w++) x += part.s[w][i][t];
            s[i] = 1.0f / sqrtf(x / (kt * 16) + eps);
        }
    }
    for (int i = 0; i < MB; i++)
        for (int j = 0; j < 2 * NB; j++)
            for (int v = 0; v < 4; v++) c[i][j][v] = 0;
    uint4 a[P][MB], b[P][NB];
    const uint4 none = make_uint4(0, 0, 0, 0);
#define FETCH(p, k)                                                                              \
    {                                                                                            \
        for (int i = 0; i < MB; i++)                                                             \
            a[p][i] = at.m + i < mt ? A[((at.m + i) * kt + (k)) * 32 + t] : none;                \
        for (int j = 0; j < NB; j++)                                                             \
            b[p][j] = at.n + j < nt ? B[((at.n + j) * kt + (k)) * 32 + t] : none;                \
    }
#pragma unroll
    for (int p = 0; p < P; p++)
        if (k0 + p < k1) FETCH(p, k0 + p)
    for (int k = k0; k < k1; k += P) {
#pragma unroll
        for (int p = 0; p < P; p++)
            if (k + p < k1) {
                float w[4] = {1, 1, 1, 1};
                if (weight) {
                    const float *x = weight + (k + p) * 16 + 2 * q;
                    w[0] = x[0], w[1] = x[1], w[2] = x[8], w[3] = x[9];
                }
#pragma unroll
                for (int i = 0; i < MB; i++) {
                    uint4 v = a[p][i];
                    if (weight) {
                        float x = s[2 * i], y = s[2 * i + 1];
                        v.x = pack(w[0] * rounded(low(v.x) * x), w[1] * rounded(high(v.x) * x));
                        v.y = pack(w[0] * rounded(low(v.y) * y), w[1] * rounded(high(v.y) * y));
                        v.z = pack(w[2] * rounded(low(v.z) * x), w[3] * rounded(high(v.z) * x));
                        v.w = pack(w[2] * rounded(low(v.w) * y), w[3] * rounded(high(v.w) * y));
                    }
#pragma unroll
                    for (int j = 0; j < NB; j++) tile_product(&c[i][2 * j], v, b[p][j]);
                }
                if (k + p + P < k1) FETCH(p, k + p + P)
            }
    }
    if (KS == 1) return true;
    for (int i = 0; i < MB; i++)
        for (int j = 0; j < 2 * NB; j++)
            for (int v = 0; v < 4; v++) part.c[warp][(i * 2 * NB + j) * 4 + v][t] = c[i][j][v];
    __syncthreads();
    if (warp) return false;
    for (int i = 0; i < MB; i++)
        for (int j = 0; j < 2 * NB; j++)
            for (int v = 0; v < 4; v++)
                for (int w = 1; w < KS; w++) c[i][j][v] += part.c[w][(i * 2 * NB + j) * 4 + v][t];
    return true;
}

FN void add_bias(float (*c)[4], const float *bias, int n) { // to one tile
    if (!bias) return;
    int q = threadIdx.x & 3;
    for (int h = 0; h < 2; h++) {
        float x = bias[n * 16 + h * 8 + 2 * q], y = bias[n * 16 + h * 8 + 2 * q + 1];
        c[h][0] += x, c[h][1] += y, c[h][2] += x, c[h][3] += y;
    }
}

// Pairs of half tiles (gate, value) become one half tile: silu(gate) * value, or
// value * sigmoid(gate). The weights are stored in that order.
template <bool SILU> FN float gated(float gate, float value) {
    gate = rounded(gate), value = rounded(value);
    return SILU ? rounded(silu(gate)) * value : value / (1.0f + expf(-gate));
}

template <bool SILU> FN uint4 gated_tile(const float (*c)[4]) {
    float d[2][4];
    for (int h = 0; h < 2; h++)
        for (int v = 0; v < 4; v++) d[h][v] = gated<SILU>(c[2 * h][v], c[2 * h + 1][v]);
    return tile_of(d);
}

// Norm, product and gate.
template <bool SILU, int MB, int NB, int KS>
FN void up(const uint4 *A, const uint4 *B, const float *norm, const float *bias, uint4 *out, int mt,
           int nt, int kt, float eps) {
    __shared__ Parts<MB, NB, KS> part;
    Place at(MB, NB, mt);
    float c[MB][2 * NB][4];
    if (!product<MB * NB < 4 ? 4 : 2>(part, c, A, B, at, mt, nt, kt, norm, eps)) return;
    for (int i = 0; i < MB && at.m + i < mt; i++) {
        for (int j = 0; j < NB; j++) add_bias(&c[i][2 * j], bias, at.n + j);
        for (int j = 0; j < NB; j += 2)
            out[((at.m + i) * (nt / 2) + (at.n + j) / 2) * 32 + threadIdx.x] =
                gated_tile<SILU>(&c[i][2 * j]);
    }
}

// x += scale * (A B' + bias)
FN void add_tile(float (*c)[4], uint4 *x, float scale) {
    uint4 old = *x;
    float d[2][4];
    for (int h = 0; h < 2; h++)
        for (int v = 0; v < 4; v++) {
            u32 w = word(old, 2 * h + (v >> 1));
            d[h][v] = (v & 1 ? high(w) : low(w)) + scale * rounded(c[h][v]);
        }
    *x = tile_of(d);
}

template <int MB, int NB, int KS>
FN void add(const uint4 *A, const uint4 *B, const float *bias, uint4 *x, float scale, int mt,
            int nt, int kt) {
    __shared__ Parts<MB, NB, KS> part;
    Place at(MB, NB, mt);
    float c[MB][2 * NB][4];
    if (!product<MB * NB < 4 ? 4 : 2>(part, c, A, B, at, mt, nt, kt)) return;
    for (int i = 0; i < MB && at.m + i < mt; i++)
        for (int j = 0; j < NB && at.n + j < nt; j++) {
            add_bias(&c[i][2 * j], bias, at.n + j);
            add_tile(&c[i][2 * j], &x[((at.m + i) * nt + at.n + j) * 32 + threadIdx.x], scale);
        }
}

// Every shape of a block that model.rs may choose from.
#define SHAPES(X)                                                                                \
    X(1, 2, 4) X(1, 2, 8) X(1, 4, 4) X(2, 2, 4) X(2, 2, 8) X(2, 4, 2)
#define KERNELS(M, N, K)                                                                         \
    KERNEL feed_up_##M##_##N##_##K(const uint4 *A, const uint4 *B, const float *w,               \
                                   const float *b, uint4 *o, int mt, int nt, int kt, float e) {  \
        up<true, M, N, K>(A, B, w, b, o, mt, nt, kt, e);                                         \
    }                                                                                            \
    KERNEL conv_up_##M##_##N##_##K(const uint4 *A, const uint4 *B, const float *w,               \
                                   const float *b, uint4 *o, int mt, int nt, int kt, float e) {  \
        up<false, M, N, K>(A, B, w, b, o, mt, nt, kt, e);                                        \
    }                                                                                            \
    KERNEL add_to_##M##_##N##_##K(const uint4 *A, const uint4 *B, const float *b, uint4 *x,      \
                                  float s, int mt, int nt, int kt) {                             \
        add<M, N, K>(A, B, b, x, s, mt, nt, kt);                                                 \
    }
SHAPES(KERNELS)

KERNEL multiply(const uint4 *A, const uint4 *B, const float *bias, uint4 *out, int mt, int nt,
                int kt) {
    __shared__ Parts<2, 2, 4> part;
    Place at(2, 2, mt);
    float c[2][4][4];
    if (!product<2>(part, c, A, B, at, mt, nt, kt)) return;
    for (int i = 0; i < 2 && at.m + i < mt; i++)
        for (int j = 0; j < 2 && at.n + j < nt; j++) {
            add_bias(&c[i][2 * j], bias, at.n + j);
            out[((at.m + i) * nt + at.n + j) * 32 + threadIdx.x] = tile_of(&c[i][2 * j]);
        }
}

// ---- Norms

// Scales a row to unit mean square, then by `weight`: 4 warps per 16 rows.
KERNEL row_norm(const uint4 *x, const float *weight, uint4 *out, int kt, float eps) {
    __shared__ float part[4][16];
    int t = threadIdx.x & 31, warp = threadIdx.x >> 5, g = t >> 2, q = t & 3;
    uint4 v[16];
    float s0 = 0, s1 = 0;
#pragma unroll
    for (int i = 0; i < 16; i++)
        if (i * 4 + warp < kt) v[i] = x[(blockIdx.x * kt + i * 4 + warp) * 32 + t];
#pragma unroll
    for (int i = 0; i < 16; i++)
        if (i * 4 + warp < kt) {
            s0 += low(v[i].x) * low(v[i].x) + high(v[i].x) * high(v[i].x) +
                  low(v[i].z) * low(v[i].z) + high(v[i].z) * high(v[i].z);
            s1 += low(v[i].y) * low(v[i].y) + high(v[i].y) * high(v[i].y) +
                  low(v[i].w) * low(v[i].w) + high(v[i].w) * high(v[i].w);
        }
    s0 = row_sum(s0), s1 = row_sum(s1);
    if (q == 0) part[warp][g] = s0, part[warp][g + 8] = s1;
    __syncthreads();
    s0 = part[0][g] + part[1][g] + part[2][g] + part[3][g];
    s1 = part[0][g + 8] + part[1][g + 8] + part[2][g + 8] + part[3][g + 8];
    s0 = 1.0f / sqrtf(s0 / (kt * 16) + eps), s1 = 1.0f / sqrtf(s1 / (kt * 16) + eps);
#pragma unroll
    for (int i = 0; i < 16; i++)
        if (i * 4 + warp < kt) {
            const float *w = weight + (i * 4 + warp) * 16 + 2 * q;
            u32 a = pack(w[0] * rounded(low(v[i].x) * s0), w[1] * rounded(high(v[i].x) * s0));
            u32 b = pack(w[0] * rounded(low(v[i].y) * s1), w[1] * rounded(high(v[i].y) * s1));
            u32 c = pack(w[8] * rounded(low(v[i].z) * s0), w[9] * rounded(high(v[i].z) * s0));
            u32 d = pack(w[8] * rounded(low(v[i].w) * s1), w[9] * rounded(high(v[i].w) * s1));
            out[(blockIdx.x * kt + i * 4 + warp) * 32 + t] = make_uint4(a, b, c, d);
        }
}

// Norm of one attention head (D tiles in one thread's hands), then the turn that tells the
// position. `turns` holds cosines, then sines, D * 8 of each per position; null: no turn.
template <int D>
FN void head_norm(float (*c)[4], const float *weight, float eps, const float *turns, int pos0,
                  int pos1) {
    int q = threadIdx.x & 3;
    float s[2] = {0, 0};
    for (int j = 0; j < 2 * D; j++)
        for (int v = 0; v < 4; v++) {
            c[j][v] = rounded(c[j][v]);
            s[v >> 1] += c[j][v] * c[j][v];
        }
    for (int h = 0; h < 2; h++) s[h] = 1.0f / sqrtf(row_sum(s[h]) / (D * 16) + eps);
    for (int j = 0; j < 2 * D; j++)
        for (int v = 0; v < 4; v++)
            c[j][v] = rounded(weight[j * 8 + 2 * q + (v & 1)] * rounded(c[j][v] * s[v >> 1]));
    if (!turns) return;
    for (int j = 0; j < D; j++)
        for (int v = 0; v < 4; v++) {
            const float *w = turns + (v >> 1 ? pos1 : pos0) * D * 16 + j * 8 + 2 * q + (v & 1);
            float x = c[j][v], y = c[j + D][v], cs = w[0], sn = w[D * 8];
            c[j][v] = rounded(rounded(x * cs) + rounded(-y * sn));
            c[j + D][v] = rounded(rounded(y * cs) + rounded(x * sn));
        }
}

// Norm, then questions, keys and values of whole heads. `weight` has one row of D * 16 numbers
// for each head of questions and keys. Values get their rows and columns swapped.
template <int MB, int KS>
FN void ear_heads(const uint4 *A, const uint4 *B, const float *norm, const float *weight,
                  const float *turns, uint4 *out, uint4 *values, int mt, float eps) {
    const int D = 6, across = 48;
    __shared__ Parts<MB, D, KS> part;
    Place at(MB, D, mt);
    int t = threadIdx.x, g = t >> 2, q = t & 3;
    float c[MB][2 * D][4];
    if (!product<2>(part, c, A, B, at, mt, 3 * across, across, norm, eps)) return;
    for (int i = 0; i < MB && at.m + i < mt; i++) {
        int m = at.m + i, pos = m * 16 + g;
        if (at.n < 2 * across) {
            head_norm<D>(c[i], weight + at.n * 16, eps, turns, pos, pos + 8);
            for (int j = 0; j < D; j++)
                out[(m * 2 * across + at.n + j) * 32 + t] = tile_of(&c[i][2 * j]);
            continue;
        }
        for (int j = 0; j < 2 * D; j++)
            for (int v = 0; v < 4; v++) {
                int row = g + 8 * (v >> 1), col = (j & 1) * 8 + 2 * q + (v & 1);
                int to = ((at.n - 2 * across + (j >> 1)) * mt + m) * 32 + (col & 7) * 4 + (row & 7) / 2;
                ((u16 *)values)[(to * 4 + (col >> 3) + 2 * (row >> 3)) * 2 + (row & 1)] =
                    round16(c[i][j][v]);
            }
    }
}
#define HEADS(M, K)                                                                              \
    KERNEL ear_heads_##M##_6_##K(const uint4 *A, const uint4 *B, const float *n, const float *w, \
                                 const float *turns, uint4 *o, uint4 *v, int mt, float eps) {    \
        ear_heads<M, K>(A, B, n, w, turns, o, v, mt, eps);                                       \
    }
HEADS(1, 1) HEADS(1, 2) HEADS(1, 4)

KERNEL sound_keys(const uint4 *A, const uint4 *B, const float *w, uint4 *o, int mt, int nt, int kt,
                  float eps) {
    __shared__ Parts<1, 8, 2> part;
    Place at(1, 8, mt);
    float c[1][16][4];
    if (!product<2>(part, c, A, B, at, mt, nt, kt)) return;
    head_norm<8>(c[0], w + at.n * 16, eps, nullptr, 0, 0);
    for (int j = 0; j < 8; j++)
        o[(at.m * nt + at.n + j) * 32 + threadIdx.x] = tile_of(&c[0][2 * j]);
}

// ---- Attention: one block of 4 warps answers 16 questions of one head. The warps share the
// keys, and their sums are added at the end. Head norms keep the scores small, so exp needs
// no largest score first.

#define WARPS 4
template <int D> struct Sums {
    float o[WARPS][2 * D * 4][32];
    float s[WARPS][2][32];
};

// `value(d, j)` is the tile of V for tile d of a head and tile j of the keys. `find` gives the place of the n-th tile of keys, or less than 0 after the last.
template <int D, class Value, class Find, class See>
FN void attention(Sums<D> &sums, const uint4 *Q, const uint4 *K, int kstride, const uint4 *V,
                  uint4 *out, Value value, Find find, See see) {
    int t = threadIdx.x & 31, warp = threadIdx.x >> 5, q = t & 3;
    float scale = 1.0f / sqrtf(D * 16.0f), o[2 * D][4], s[2] = {0, 0};
    uint4 ask[D];
    for (int d = 0; d < D; d++) {
        ask[d] = Q[d * 32 + t];
        for (int v = 0; v < 4; v++) o[2 * d][v] = o[2 * d + 1][v] = 0;
    }
    for (int n = warp, j; (j = find(n)) >= 0; n += WARPS) {
        uint4 k[D], w[D];
#pragma unroll
        for (int d = 0; d < D; d++) k[d] = K[(j * kstride + d) * 32 + t];
#pragma unroll
        for (int d = 0; d < D; d++) w[d] = V[value(d, j) * 32 + t];
        float p[2][4] = {};
#pragma unroll
        for (int d = 0; d < D; d++) tile_product(p, ask[d], k[d]);
        for (int h = 0; h < 2; h++)
            for (int v = 0; v < 4; v++) {
                int key = j * 16 + h * 8 + 2 * q + (v & 1);
                float x = see(v >> 1, key) ? expf(fminf(p[h][v] * scale, 80.0f)) : 0.0f;
                p[h][v] = x;
                s[v >> 1] += x;
            }
        uint4 a = tile_of(p);
#pragma unroll
        for (int d = 0; d < D; d++) tile_product(&o[2 * d], a, w[d]);
    }
    for (int j = 0; j < 2 * D; j++)
        for (int v = 0; v < 4; v++) sums.o[warp][j * 4 + v][t] = o[j][v];
    for (int h = 0; h < 2; h++) sums.s[warp][h][t] = row_sum(s[h]);
    __syncthreads();
    // The warps share the last step too
    for (int h = 0; h < 2; h++) {
        s[h] = 0;
        for (int w = 0; w < WARPS; w++) s[h] += sums.s[w][h][t];
        s[h] = s[h] > 0 ? 1.0f / s[h] : 0.0f;
    }
    for (int d = warp; d < D; d += WARPS) {
        float c[2][4];
        for (int h = 0; h < 2; h++)
            for (int v = 0; v < 4; v++) {
                float x = 0;
                for (int w = 0; w < WARPS; w++) x += sums.o[w][(2 * d + h) * 4 + v][t];
                c[h][v] = x * s[v >> 1];
            }
        out[d * 32 + t] = tile_of(c);
    }
}

// Q holds questions, then keys, 48 tiles each per 16 frames; V has its rows and columns swapped.
KERNEL encoder_attention(const uint4 *QK, const uint4 *V, uint4 *out, int mt, const Counts *n) {
    __shared__ Sums<6> sums;
    int m = blockIdx.x % mt, h = blockIdx.x / mt, frames = n->heard;
    attention<6>(sums, QK + (m * 96 + h * 6) * 32, QK + (48 + h * 6) * 32, 96,
                 V + h * 6 * mt * 32, out + (m * 48 + h * 6) * 32,
                 [=](int d, int j) { return d * mt + j; },
                 [=](int j) { return j < mt ? j : -1; }, [=](int, int key) { return key < frames; });
}

// ---- The encoder's other jobs

// One word (columns 2q, 2q + 1 of a half) of a row, or zero outside of 0 to `rows`.
FN u32 look(const u32 *x, int row, int rows, int kt, int k, int half, int q) {
    if (row < 0 || row >= rows) return 0;
    return x[word_at((row >> 4) * kt + k, row & 15, half, q)];
}

// Each channel's own 9-frame filter, batch norm (`after`: factor, then shift) and silu.
KERNEL conv_time(const u32 *x, const float *weight, const float *bias, const float *after,
                 uint4 *out, const Counts *n, int kt) {
    int t = threadIdx.x, g = t >> 2, q = t & 3, m = blockIdx.x / (kt / 4), frames = n->heard;
    for (int k = blockIdx.x % (kt / 4) * 4, last = k + 4; k < last; k++) {
        float c[2][4];
        for (int h = 0; h < 2; h++) {
            int ch = k * 16 + h * 8 + 2 * q;
            for (int r = 0; r < 2; r++) {
                float a = bias[ch], b = bias[ch + 1];
                int row = m * 16 + g + 8 * r;
#pragma unroll
                for (int d = 0; d < 9; d++) {
                    u32 w = look(x, row + d - 4, frames, kt, k, h, q);
                    a += low(w) * weight[ch * 9 + d], b += high(w) * weight[ch * 9 + 9 + d];
                }
                a = rounded(rounded(a) * after[ch * 2] + after[ch * 2 + 1]);
                b = rounded(rounded(b) * after[ch * 2 + 2] + after[ch * 2 + 3]);
                c[h][2 * r] = silu(a), c[h][2 * r + 1] = silu(b);
            }
        }
        out[(m * kt + k) * 32 + t] = tile_of(c);
    }
}

// The first filters over the sound features, 1 to 256 channels, every second frame and row.
// A row of the result is a frame and a feature: 4 tiles of rows per frame.
KERNEL conv_first(const float *x, const float *stats, const float *weight, const float *bias,
                  uint4 *out, const Counts *n) {
    int t = threadIdx.x, g = t >> 2, q = t & 3, time = blockIdx.x >> 2, part = blockIdx.x & 3;
    int frames = n->sound;
    float in[2][9];
    for (int r = 0; r < 2; r++)
        for (int i = 0; i < 9; i++) {
            int a = 2 * time + i / 3 - 1, f = 2 * (part * 16 + g + 8 * r) + i % 3 - 1;
            bool there = a >= 0 && a < frames && f >= 0 && f < 128;
            in[r][i] = there ? rounded((x[a * 128 + f] - stats[f]) / stats[128 + f]) : 0.0f;
        }
    for (int k = 0; k < 16; k++) {
        float c[2][4];
        for (int h = 0; h < 2; h++)
            for (int v = 0; v < 4; v++) {
                int ch = k * 16 + h * 8 + 2 * q + (v & 1);
                float s = bias[ch];
#pragma unroll
                for (int i = 0; i < 9; i++) s += in[v >> 1][i] * weight[ch * 9 + i];
                c[h][v] = silu(rounded(s));
            }
        out[(blockIdx.x * 16 + k) * 32 + t] = tile_of(c);
    }
}

// Each channel's own 3 x 3 filter, every second frame and row. `wide`: tiles of rows per
// frame of the input; the result has half as many rows, at least one tile.
KERNEL conv_apart(const u32 *x, const float *weight, const float *bias, uint4 *out,
                  const Counts *n, int wide) {
    int t = threadIdx.x, g = t >> 2, q = t & 3, half_wide = wide / 2;
    int tile = blockIdx.x >> 2, time = tile / half_wide, part = tile % half_wide;
    int frames = wide == 4 ? n->half : n->quarter;
    for (int k = (blockIdx.x & 3) * 4, last = k + 4; k < last; k++) {
        float c[2][4];
        for (int h = 0; h < 2; h++) {
            int ch = k * 16 + h * 8 + 2 * q;
            for (int r = 0; r < 2; r++) {
                float a = bias[ch], b = bias[ch + 1];
#pragma unroll
                for (int i = 0; i < 9; i++) {
                    int at = 2 * time + i / 3 - 1, f = 2 * (part * 16 + g + 8 * r) + i % 3 - 1;
                    if (at < 0 || at >= frames || f < 0 || f >= wide * 16) continue;
                    u32 w = x[word_at((at * wide + (f >> 4)) * 16 + k, f & 15, h, q)];
                    a += low(w) * weight[ch * 9 + i], b += high(w) * weight[ch * 9 + 9 + i];
                }
                c[h][2 * r] = a, c[h][2 * r + 1] = b;
            }
        }
        out[(tile * 16 + k) * 32 + t] = tile_of(c);
    }
}

// Mixes the channels, then silu. With `flat`, a frame's 16 rows become one row of 4096.
template <bool FLAT>
FN void mix(const uint4 *A, const uint4 *B, const float *bias, uint4 *out, int mt) {
    __shared__ Parts<4, 2, 1> part;
    Place at(4, 2, mt);
    int t = threadIdx.x, g = t >> 2, q = t & 3;
    float c[4][4][4];
    product<2>(part, c, A, B, at, mt, 16, 16);
    for (int i = 0; i < 4 && at.m + i < mt; i++)
        for (int j = 0; j < 2; j++) {
            float(*d)[4] = &c[i][2 * j];
            add_bias(d, bias, at.n + j);
            for (int h = 0; h < 2; h++)
                for (int v = 0; v < 4; v++) d[h][v] = silu(rounded(d[h][v]));
            int m = at.m + i, k = at.n + j;
            if constexpr (!FLAT)
                out[(m * 16 + k) * 32 + t] = tile_of(d);
            else
                for (int v = 0; v < 4; v++) {
                    int h = v & 1, r = v >> 1, tile = (m >> 4) * 256 + (g + 8 * r) * 16 + k;
                    ((u32 *)out)[word_at(tile, m & 15, h, q)] = pack(d[h][2 * r], d[h][2 * r + 1]);
                }
        }
}
KERNEL conv_mix(const uint4 *A, const uint4 *B, const float *b, uint4 *o, int mt) {
    mix<false>(A, B, b, o, mt);
}
KERNEL conv_flat(const uint4 *A, const uint4 *B, const float *b, uint4 *o, int mt) {
    mix<true>(A, B, b, o, mt);
}

// ---- Sound features

struct Wave {
    float x, y;
};
FN Wave operator+(Wave a, Wave b) { return {a.x + b.x, a.y + b.y}; }
FN Wave operator-(Wave a, Wave b) { return {a.x - b.x, a.y - b.y}; }
FN Wave operator*(Wave a, Wave b) { return {a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x}; }
FN Wave turn(Wave a) { return {a.y, -a.x}; } // times -i

FN void fourier4(Wave &a, Wave &b, Wave &c, Wave &d) {
    Wave s = a + c, u = a - c, v = b + d, w = turn(b - d);
    a = s + v, b = u + w, c = s - v, d = u - w;
}

// Two frames at once (as the real and imaginary part of one signal of 512): the loudness in
// 128 bands, as logarithms.
KERNEL features(const float *wave, const float *window, const Wave *circle, const float *mel,
                const int *range, float *out, const Counts *n) {
    __shared__ Wave z[2][512];
    int t = threadIdx.x, f = 2 * blockIdx.x, frames = n->sound; // 64 threads
    if (f >= frames) return;
    for (int i = t; i < 512; i += 64) {
        bool in = i < 400;
        z[0][i].x = in ? wave[f * 160 + i] * window[i] : 0.0f;
        z[0][i].y = in && f + 1 < frames ? wave[f * 160 + 160 + i] * window[i] : 0.0f;
    }
    for (int pass = 0, m = 1; pass < 3; pass++, m *= 8) {
        __syncthreads();
        Wave v[8];
        int in = t % m;
        for (int r = 0; r < 8; r++) v[r] = z[pass & 1][t + r * 64] * circle[r * in * (64 / m)];
        const float h = 0.70710678f;
        for (int r = 0; r < 4; r++) {
            Wave a = v[r] + v[r + 4], b = v[r] - v[r + 4];
            v[r] = a, v[r + 4] = b;
        }
        v[5] = v[5] * Wave{h, -h}, v[6] = turn(v[6]), v[7] = v[7] * Wave{-h, -h};
        fourier4(v[0], v[1], v[2], v[3]);
        fourier4(v[4], v[5], v[6], v[7]);
        int to = t / m * m * 8 + in;
        for (int r = 0; r < 8; r++) z[~pass & 1][to + r * m] = v[(r >> 1) + (r & 1) * 4];
    }
    __syncthreads();
    for (int band = t; band < 128; band += 64) {
        float a = 0, b = 0;
        for (int k = range[band * 2]; k < range[band * 2 + 1]; k++) {
            Wave p = z[1][k], m = z[1][(512 - k) & 511];
            Wave c = {(p.x + m.x) / 2, (p.y - m.y) / 2}, d = {(p.y + m.y) / 2, (m.x - p.x) / 2};
            float w = mel[band * 257 + k];
            a += w * (c.x * c.x + c.y * c.y), b += w * (d.x * d.x + d.y * d.y);
        }
        const float least = 5.9604645e-8f; // 2 to the power of -24
        out[f * 128 + band] = logf(a + least);
        if (f + 1 < frames) out[f * 128 + 128 + band] = logf(b + least);
    }
}

// Mean of each band, then what to divide by. A block has 8 bands and 32 threads for each.
KERNEL feature_stats(const float *x, float *stats, const Counts *n) {
    int row = threadIdx.x >> 5, part = threadIdx.x & 31, frames = n->sound;
    int band = blockIdx.x * 8 + row;
    float mean = 0, sum = 0;
    for (int pass = 0; pass < 2; pass++) {
        sum = 0;
        for (int f = part; f < frames; f += 32) {
            float v = x[f * 128 + band] - mean;
            sum += pass ? v * v : v;
        }
        for (int d = 1; d < 32; d *= 2) sum += __shfl_xor_sync(0xffffffffu, sum, d);
        if (!pass) mean = sum / frames;
    }
    if (part) return;
    stats[band] = mean;
    stats[128 + band] = sqrtf(sum / (frames - 1)) + 1e-5f;
}

// ---- The decoder: few rows, so reading the weights is what takes time.

// One word piece: its number, its text (below 0: none), its place, and the frames it hears. A text may be a
// branch of text 0: it then sees that text's places before `trunk`, and its own from there.
struct Row {
    int id, text, at, from, to, trunk;
};
#define ROOM 10  // tiles of places in a text
#define TEXTS 64
struct Rows { // 16 of them; for all together the texts, their last places, and the sound tiles
    int texts, from, to, none;
    int text[TEXTS], last[TEXTS];
    Row row[16];
};

// Brings what the program wrote to the shared memory onto the card.
KERNEL fetch(const u32 *shared, u32 *own, int count) {
    int i = blockIdx.x * 256 + threadIdx.x;
    if (i < count) own[i] = shared[i];
}

// The weights' rows for the word pieces. After the first step (`shift` 0), they are what the
// steps before have put into `ids`, by text and place.
KERNEL embed(const u32 *ids, const u32 *table, uint4 *x, const Rows *rows, int shift, int kt) {
    int m = blockIdx.x, t = threadIdx.x, g = (t & 31) >> 2, q = t & 3;
    for (int k = t >> 5; k < kt; k += 4) { // 4 warps
        u32 w[4] = {0, 0, 0, 0};
        for (int i = 0; i < 2; i++) {
            Row r = rows[m].row[g + 8 * i];
            if (r.text < 0) continue;
            u32 id = shift ? ids[r.text * ROOM * 16 + r.at + shift] : r.id;
            for (int h = 0; h < 2; h++)
                w[i + 2 * h] = table[word_at((id >> 4) * kt + k, id & 15, h, q)];
        }
        x[(m * kt + k) * 32 + (t & 31)] = make_uint4(w[0], w[1], w[2], w[3]);
    }
}

// Questions, keys and values of the look at the text so far: 8 + 4 + 4 blocks per 16 rows.
// Keys and values go to their positions in the memory of their text.
template <int P, int NB, int KS>
FN void text_heads(const uint4 *x, const uint4 *B, const float *weight, const float *head_weight, const float *turns, uint4 *Q, u32 *K, u16 *V, const Rows *rows, int shift, int mt, float eps) {
    __shared__ Parts<1, NB, KS> part;
    int m = blockIdx.x % mt, n = blockIdx.x / mt, t = threadIdx.x, g = t >> 2, q = t & 3;
    float c[1][16][4];
    Place at(1, NB, mt);
    if (!product<P>(part, c, x, B, at, mt, 128, 64, weight, eps)) return;
    Row r[2] = {rows[m].row[g], rows[m].row[g + 8]};
    if (n < 12)
        head_norm<8>(c[0], head_weight + (n < 8 ? 0 : 128), eps, turns, r[0].at + shift,
                     r[1].at + shift);
    if (n < 8) {
        for (int j = 0; j < 8; j++) Q[(m * 64 + n * 8 + j) * 32 + t] = tile_of(&c[0][2 * j]);
        return;
    }
    for (int i = 0; i < 2; i++) {
        int pos = r[i].at + shift, text = r[i].text;
        if (text < 0) continue;
        for (int j = 0; j < 16; j++) {
            float a = c[0][j][2 * i], b = c[0][j][2 * i + 1];
            int tile = (n & 3) * 8 + (j >> 1);
            if (n < 12) {
                K[word_at((text * ROOM + (pos >> 4)) * 32 + tile, pos & 15, j & 1, q)] = pack(a, b);
                continue;
            }
            tile = (text * 32 + tile) * ROOM + (pos >> 4);
            for (int e = 0; e < 2; e++) {
                int w = word_at(tile, (j & 1) * 8 + 2 * q + e, pos >> 3 & 1, pos >> 1 & 3);
                V[w * 2 + (pos & 1)] = round16(e ? b : a);
            }
        }
    }
}
KERNEL text_heads_2_8_4(const uint4 *x, const uint4 *B, const float *weight, const float *head_weight, const float *turns, uint4 *Q, u32 *K, u16 *V, const Rows *rows, int shift, int mt, float eps) {
    text_heads<2, 8, 4>(x, B, weight, head_weight, turns, Q, K, V, rows, shift, mt, eps);
}
KERNEL text_heads_4_8_4(const uint4 *x, const uint4 *B, const float *weight, const float *head_weight, const float *turns, uint4 *Q, u32 *K, u16 *V, const Rows *rows, int shift, int mt, float eps) {
    text_heads<4, 8, 4>(x, B, weight, head_weight, turns, Q, K, V, rows, shift, mt, eps);
}
KERNEL text_heads_4_8_2(const uint4 *x, const uint4 *B, const float *weight, const float *head_weight, const float *turns, uint4 *Q, u32 *K, u16 *V, const Rows *rows, int shift, int mt, float eps) {
    text_heads<4, 8, 2>(x, B, weight, head_weight, turns, Q, K, V, rows, shift, mt, eps);
}

KERNEL text_attention(const uint4 *Q, const uint4 *K, const uint4 *V, uint4 *out,
                      const Rows *rows, int shift, int mt) {
    __shared__ Sums<8> sums;
    int m = blockIdx.x % mt, h = blockIdx.x / mt, g = (threadIdx.x & 31) >> 2;
    const Rows *r = &rows[m];
    int first[2], last[2], trunk[2]; // places in the memory of all texts
    for (int i = 0; i < 2; i++) {
        Row x = r->row[g + 8 * i];
        first[i] = x.text * ROOM * 16 + x.trunk;
        last[i] = x.text < 0 ? -1 : x.text * ROOM * 16 + x.at + shift;
        trunk[i] = x.text < 0 ? 0 : x.trunk;
    }
    // Two heads share their keys. A key's place counts through all texts
    int pair = h / 2 * 8;
    auto find = [=](int n) {
        for (int i = 0; i < r->texts; i++) {
            int tiles = min((r->last[i] + shift) / 16 + 1, ROOM);
            if (n < tiles) return r->text[i] * ROOM + n;
            n -= tiles;
        }
        return -1;
    };
    attention<8>(sums, Q + (m * 64 + h * 8) * 32, K + pair * 32, 32, V,
                 out + (m * 64 + h * 8) * 32,
                 [=](int d, int j) { return (j / ROOM * 32 + pair + d) * ROOM + j % ROOM; }, find,
                 [=](int i, int key) { return key < trunk[i] || key >= first[i] && key <= last[i]; });
}

template <int P, int NB, int KS>
FN void sound_questions(const uint4 *x, const uint4 *B, const float *weight, const float *head_weight, uint4 *Q, int mt, float eps) {
    __shared__ Parts<1, NB, KS> part;
    int m = blockIdx.x % mt, n = blockIdx.x / mt;
    float c[1][16][4];
    Place at(1, NB, mt);
    if (!product<P>(part, c, x, B, at, mt, 128, 64, weight, eps)) return;
    head_norm<8>(c[0], head_weight, eps, nullptr, 0, 0);
    for (int j = 0; j < 8; j++) Q[(m * 64 + n * 8 + j) * 32 + threadIdx.x] = tile_of(&c[0][2 * j]);
}
KERNEL sound_questions_2_8_4(const uint4 *x, const uint4 *B, const float *weight, const float *head_weight, uint4 *Q, int mt, float eps) {
    sound_questions<2, 8, 4>(x, B, weight, head_weight, Q, mt, eps);
}
KERNEL sound_questions_4_8_4(const uint4 *x, const uint4 *B, const float *weight, const float *head_weight, uint4 *Q, int mt, float eps) {
    sound_questions<4, 8, 4>(x, B, weight, head_weight, Q, mt, eps);
}
KERNEL sound_questions_4_8_2(const uint4 *x, const uint4 *B, const float *weight, const float *head_weight, uint4 *Q, int mt, float eps) {
    sound_questions<4, 8, 2>(x, B, weight, head_weight, Q, mt, eps);
}

// Keys and values of all layers lie side by side: 256 tiles; `layer` picks its 64.
KERNEL sound_attention(const uint4 *Q, const uint4 *K, const uint4 *V, uint4 *out,
                       const Rows *rows, int layer, int mt, int ft) {
    __shared__ Sums<8> sums;
    int m = blockIdx.x % mt, h = blockIdx.x / mt, d = layer * 64 + h * 8;
    int g = (threadIdx.x & 31) >> 2, first = rows[m].from, last = min(rows[m].to, ft);
    Row r[2] = {rows[m].row[g], rows[m].row[g + 8]};
    attention<8>(sums, Q + (m * 64 + h * 8) * 32, K + d * 32, 256, V + d * ft * 32,
                 out + (m * 64 + h * 8) * 32, [=](int d, int j) { return d * ft + j; },
                 [=](int n) { return first + n < last ? first + n : -1; },
                 [=](int i, int key) { return key >= r[i].from && key < r[i].to; });
}

template <int P, int NB, int KS>
FN void few_add(const uint4 *A, const uint4 *B, uint4 *x, int mt, int kt) {
    __shared__ Parts<1, NB, KS> part;
    int m = blockIdx.x % mt, n = blockIdx.x / mt * NB;
    float c[1][2 * NB][4];
    Place at(1, NB, mt);
    if (!product<P>(part, c, A, B, at, mt, 64, kt)) return;
    for (int j = 0; j < NB; j++) add_tile(&c[0][2 * j], &x[(m * 64 + n + j) * 32 + threadIdx.x], 1);
}
KERNEL few_add_2_4_4(const uint4 *A, const uint4 *B, uint4 *x, int mt, int kt) {
    few_add<2, 4, 4>(A, B, x, mt, kt);
}
KERNEL few_add_4_4_4(const uint4 *A, const uint4 *B, uint4 *x, int mt, int kt) {
    few_add<4, 4, 4>(A, B, x, mt, kt);
}
KERNEL few_add_2_4_8(const uint4 *A, const uint4 *B, uint4 *x, int mt, int kt) {
    few_add<2, 4, 8>(A, B, x, mt, kt);
}
KERNEL few_add_4_4_2(const uint4 *A, const uint4 *B, uint4 *x, int mt, int kt) {
    few_add<4, 4, 2>(A, B, x, mt, kt);
}
KERNEL few_add_4_2_8(const uint4 *A, const uint4 *B, uint4 *x, int mt, int kt) {
    few_add<4, 2, 8>(A, B, x, mt, kt);
}
KERNEL few_add_4_4_8(const uint4 *A, const uint4 *B, uint4 *x, int mt, int kt) {
    few_add<4, 4, 8>(A, B, x, mt, kt);
}
KERNEL few_add_4_8_2(const uint4 *A, const uint4 *B, uint4 *x, int mt, int kt) {
    few_add<4, 8, 2>(A, B, x, mt, kt);
}
KERNEL few_add_2_8_4(const uint4 *A, const uint4 *B, uint4 *x, int mt, int kt) {
    few_add<2, 8, 4>(A, B, x, mt, kt);
}

template <int P, int NB, int KS>
FN void few_up(const uint4 *x, const uint4 *B, const float *weight, uint4 *out, int mt, float eps) {
    __shared__ Parts<1, NB, KS> part;
    int m = blockIdx.x % mt, n = blockIdx.x / mt * NB;
    float c[1][2 * NB][4];
    Place at(1, NB, mt);
    if (!product<P>(part, c, x, B, at, mt, 1024, 64, weight, eps)) return;
    for (int j = 0; j < NB; j += 2)
        out[(m * 192 + (n + j) / 2) * 32 + threadIdx.x] = gated_tile<true>(&c[0][2 * j]);
}
KERNEL few_up_2_4_4(const uint4 *x, const uint4 *B, const float *weight, uint4 *out, int mt, float eps) {
    few_up<2, 4, 4>(x, B, weight, out, mt, eps);
}
KERNEL few_up_4_4_4(const uint4 *x, const uint4 *B, const float *weight, uint4 *out, int mt, float eps) {
    few_up<4, 4, 4>(x, B, weight, out, mt, eps);
}
KERNEL few_up_2_4_8(const uint4 *x, const uint4 *B, const float *weight, uint4 *out, int mt, float eps) {
    few_up<2, 4, 8>(x, B, weight, out, mt, eps);
}
KERNEL few_up_4_4_2(const uint4 *x, const uint4 *B, const float *weight, uint4 *out, int mt, float eps) {
    few_up<4, 4, 2>(x, B, weight, out, mt, eps);
}
KERNEL few_up_4_2_8(const uint4 *x, const uint4 *B, const float *weight, uint4 *out, int mt, float eps) {
    few_up<4, 2, 8>(x, B, weight, out, mt, eps);
}
KERNEL few_up_4_4_8(const uint4 *x, const uint4 *B, const float *weight, uint4 *out, int mt, float eps) {
    few_up<4, 4, 8>(x, B, weight, out, mt, eps);
}
KERNEL few_up_4_8_2(const uint4 *x, const uint4 *B, const float *weight, uint4 *out, int mt, float eps) {
    few_up<4, 8, 2>(x, B, weight, out, mt, eps);
}
KERNEL few_up_2_8_4(const uint4 *x, const uint4 *B, const float *weight, uint4 *out, int mt, float eps) {
    few_up<2, 8, 4>(x, B, weight, out, mt, eps);
}

// A value and its number in one word that sorts by value, and then by the smaller number.
FN u64 rank(float x, u32 id) {
    int b = (int)__float_as_uint(x);
    return (u64)(b < 0 ? ~b : b | 0x80000000) << 32 | ~id;
}
FN u64 best_of_row(u64 x) {
    for (int d = 1; d <= 2; d *= 2) {
        u64 y = (u64)__shfl_xor_sync(0xffffffffu, (u32)(x >> 32), d) << 32 |
                __shfl_xor_sync(0xffffffffu, (u32)x, d);
        x = x > y ? x : y;
    }
    return x;
}

// The likeliest next word piece of every row.
template <int P, int NB, int KS>
FN void next_piece(const uint4 *x, const uint4 *B, const float *weight, u64 *best, const Rows *rows, int mt, float eps) {
    __shared__ Parts<1, NB, KS> part;
    int m = blockIdx.x % mt, n = blockIdx.x / mt * NB, g = (threadIdx.x & 31) >> 2;
    int q = threadIdx.x & 3;
    float c[1][2 * NB][4];
    Place at(1, NB, mt);
    if (!product<P>(part, c, x, B, at, mt, 1024, 64, weight, eps)) return;
    u64 r[2] = {0, 0};
    for (int j = 0; j < 2 * NB; j++)
        for (int v = 0; v < 4; v++)
            r[v >> 1] = max(r[v >> 1], rank(rounded(c[0][j][v]), n * 16 + j * 8 + 2 * q + (v & 1)));
    for (int h = 0; h < 2; h++) {
        u64 y = best_of_row(r[h]);
        if (q == 0) atomicMax(&best[m * 16 + g + 8 * h], y);
    }
}
KERNEL next_piece_2_4_4(const uint4 *x, const uint4 *B, const float *weight, u64 *best, const Rows *rows, int mt, float eps) {
    next_piece<2, 4, 4>(x, B, weight, best, rows, mt, eps);
}
KERNEL next_piece_4_4_4(const uint4 *x, const uint4 *B, const float *weight, u64 *best, const Rows *rows, int mt, float eps) {
    next_piece<4, 4, 4>(x, B, weight, best, rows, mt, eps);
}
KERNEL next_piece_2_4_8(const uint4 *x, const uint4 *B, const float *weight, u64 *best, const Rows *rows, int mt, float eps) {
    next_piece<2, 4, 8>(x, B, weight, best, rows, mt, eps);
}
KERNEL next_piece_4_4_2(const uint4 *x, const uint4 *B, const float *weight, u64 *best, const Rows *rows, int mt, float eps) {
    next_piece<4, 4, 2>(x, B, weight, best, rows, mt, eps);
}
KERNEL next_piece_4_2_8(const uint4 *x, const uint4 *B, const float *weight, u64 *best, const Rows *rows, int mt, float eps) {
    next_piece<4, 2, 8>(x, B, weight, best, rows, mt, eps);
}
KERNEL next_piece_4_4_8(const uint4 *x, const uint4 *B, const float *weight, u64 *best, const Rows *rows, int mt, float eps) {
    next_piece<4, 4, 8>(x, B, weight, best, rows, mt, eps);
}
KERNEL next_piece_4_8_2(const uint4 *x, const uint4 *B, const float *weight, u64 *best, const Rows *rows, int mt, float eps) {
    next_piece<4, 8, 2>(x, B, weight, best, rows, mt, eps);
}
KERNEL next_piece_2_8_4(const uint4 *x, const uint4 *B, const float *weight, u64 *best, const Rows *rows, int mt, float eps) {
    next_piece<2, 8, 4>(x, B, weight, best, rows, mt, eps);
}
// Writes the next pieces to `out`, step by step, and to their places in `ids`.
KERNEL next_pick(u64 *best, u32 *ids, u32 *out, const Rows *rows, int shift, int mt) {
    Row r = rows[blockIdx.x].row[threadIdx.x];
    int i = blockIdx.x * 16 + threadIdx.x, to = r.at + shift + 1;
    u32 id = ~(u32)best[i];
    best[i] = 0;
    out[shift * mt * 16 + i] = id;
    if (r.text >= 0 && to < ROOM * 16) ids[r.text * ROOM * 16 + to] = id;
}

// The guess layer's last step: the likeliest piece of every encoder frame, which is already in
// `best`, or NOTHING if the row for "no new piece here" (`blank`, with the norm's weight in it)
// scores higher. One warp per 16 frames.
KERNEL guess_pick(const uint4 *x, const float *blank, u64 *best, u32 *out, int kt, float eps) {
    const u32 NOTHING = ~0u;
    int m = blockIdx.x, t = threadIdx.x, g = t >> 2, q = t & 3;
    float dot[2] = {0, 0}, size[2] = {0, 0};
    for (int k = 0; k < kt; k++) {
        uint4 v = x[(m * kt + k) * 32 + t];
        const float *w = blank + k * 16 + 2 * q;
        u32 left[2] = {v.x, v.y}, right[2] = {v.z, v.w};
        for (int h = 0; h < 2; h++) {
            dot[h] += low(left[h]) * w[0] + high(left[h]) * w[1] + low(right[h]) * w[8] +
                      high(right[h]) * w[9];
            size[h] += square(left[h]) + square(right[h]);
        }
    }
    for (int h = 0; h < 2; h++) {
        float nothing = row_sum(dot[h]) / sqrtf(row_sum(size[h]) / (kt * 16) + eps);
        if (q) continue;
        int i = m * 16 + g + 8 * h;
        u32 r = (u32)(best[i] >> 32); // see `rank`
        float value = bits(r & 0x80000000 ? r ^ 0x80000000 : ~r);
        out[i] = nothing > value ? NOTHING : ~(u32)best[i];
        best[i] = 0;
    }
}

// Log probability of the piece after each row: first the largest value and the sum of 64
// pieces relative to it, then all of them together.
KERNEL chances(const uint4 *x, const uint4 *B, const float *weight, const u32 *wanted_ids,
               float *some, float *wanted, const Rows *rows, int mt, float eps) {
    __shared__ Parts<1, 4, 2> part;
    int m = blockIdx.x % mt, n = blockIdx.x / mt * 4, g = (threadIdx.x & 31) >> 2;
    int q = threadIdx.x & 3;
    float c[1][8][4];
    Place at(1, 4, mt);
    if (!product<2>(part, c, x, B, at, mt, 1024, 64, weight, eps)) return;
    for (int h = 0; h < 2; h++) {
        int row = g + 8 * h;
        Row r = rows[m].row[row];
        float top = -3e38f, sum = 0;
        u32 next = r.text >= 0 ? wanted_ids[m * 16 + row] : ~0u;
        for (int j = 0; j < 8; j++)
            for (int v = 2 * h; v < 2 * h + 2; v++) {
                top = fmaxf(top, c[0][j][v]);
                if (n * 16 + j * 8 + 2 * q + (v & 1) == next) wanted[m * 16 + row] = c[0][j][v];
            }
        top = fmaxf(top, __shfl_xor_sync(0xffffffffu, top, 1));
        top = fmaxf(top, __shfl_xor_sync(0xffffffffu, top, 2));
        for (int j = 0; j < 8; j++)
            for (int v = 2 * h; v < 2 * h + 2; v++) sum += expf(c[0][j][v] - top);
        sum = row_sum(sum);
        float *to = some + ((m * 16 + row) * 256 + n / 4) * 2;
        if (q == 0) to[0] = top, to[1] = sum;
    }
}
KERNEL chance(const float *some, const float *wanted, float *out) {
    const float *x = some + (blockIdx.x * 32 + threadIdx.x) * 512;
    float top = -3e38f, sum = 0;
    for (int i = 0; i < 256; i++) top = fmaxf(top, x[2 * i]);
    for (int i = 0; i < 256; i++) sum += x[2 * i + 1] * expf(x[2 * i] - top);
    int row = blockIdx.x * 32 + threadIdx.x;
    out[row] = wanted[row] - top - logf(sum);
}
