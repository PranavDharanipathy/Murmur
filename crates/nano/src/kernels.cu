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

// ---- Thin weights. Reading them is most of the work where there are few rows, so they are stored in
// 12 bits each: sign, 7 bits of fraction, and 4 bits of exponent above the least one of their 16
// rows. A tile takes 384 bytes: for every thread two words, then one more for every thread. All
// tiles are followed by one word for each 16 rows, with that least exponent for two numbers.

struct ThinTile {
    uint2 a;
    u32 b;
};
// Tile k of row n of B, which is kt tiles wide. The thin ones lie in the order in which a block reads
// them, 8 rows side by side: the card's memory is slow where short reads lie far apart.
FN int thin_at(int n, int k, int kt) { return (n & ~7) * kt + k * 8 + (n & 7); }
FN ThinTile take(const u32 *B, int n, int k, int kt, int t) {
    const u32 *at = B + thin_at(n, k, kt) * 96;
    return {((const uint2 *)at)[t], at[64 + t]};
}
FN uint4 take(const uint4 *B, int n, int k, int kt, int t) { return B[(n * kt + k) * 32 + t]; }
FN u32 least(const u32 *B, int nt, int kt, int n) { return n < nt ? B[nt * kt * 96 + n] : 0; }
FN u32 least(const uint4 *B, int nt, int kt, int n) { return 0; }

// The first three words keep their places, and the gaps in them hold the fourth.
FN uint4 whole(const ThinTile &x, u32 least) {
    const u32 mine = 0x87ff87ff;
    u32 w = x.a.x >> 11 & 0x000f000f | x.a.y >> 7 & 0x00f000f0 | x.b >> 3 & 0x07000700 |
            x.b << 1 & 0x80008000;
    return make_uint4((x.a.x & mine) + least, (x.a.y & mine) + least, (x.b & mine) + least, w + least);
}
FN uint4 whole(const uint4 &x, u32) { return x; }

// Asks for memory that will be needed later, without waiting for it.
FN void ask_early(const void *at) { asm volatile("prefetch.global.L2 [%0];" : : "l"(at)); }
FN void ask_tile(const u32 *B, int n, int k, int kt, int t) {
    ask_early(B + thin_at(n, k, kt) * 96 + t * 3);
}
FN void ask_tile(const uint4 *B, int n, int k, int kt, int t) { ask_early(B + (n * kt + k) * 32 + t); }

// Asks for the weights of the next kernel, so that the memory has work until that one runs. All
// threads of this kernel share `lines` lines of 128 bytes.
FN void ask_next(const u32 *next, int lines) {
    for (int i = blockIdx.x * blockDim.x + threadIdx.x; i < lines; i += gridDim.x * blockDim.x)
        ask_early(next + i * 32);
}

// ---- Weights ahead of time. The encoder has 700 MB of them, and on a short phrase reading them takes
// most of the time. They lie in one line, in the order in which they are needed. While a kernel works, it
// also has some of those for the next kernels brought into the card's shared cache. So the card's
// memory is hardly ever idle, and kernels find their own weights in that cache.

// `count` tiles of weights to bring. The first `blocks` blocks of the kernel do nothing else. If there
// are none, every warp asks for its share while it works, some at each 8th of its `steps`.
struct Ahead {
    const uint4 *at;
    int count, blocks, steps;
    FN void read() const { // for those first blocks
        const int WAY = 4; // tiles that a warp has on their way
        int warps = blockDim.x >> 5, all = blocks * warps, t = threadIdx.x & 31;
        uint4 v[WAY];
        for (int p = 0; p < WAY; p++) v[p] = make_uint4(0, 0, 0, 0);
        u32 sum = 0;
        for (int i = blockIdx.x * warps + (threadIdx.x >> 5); i < count; i += WAY * all)
#pragma unroll
            for (int p = 0; p < WAY; p++) {
                sum ^= v[p].x ^ v[p].y ^ v[p].z ^ v[p].w;
                if (i + p * all < count) v[p] = at[(i + p * all) * 32 + t];
            }
        for (int p = 0; p < WAY; p++) sum ^= v[p].x ^ v[p].y ^ v[p].z ^ v[p].w;
        if (count < 0) *(volatile u32 *)at = sum; // never so, but the compiler has to read for it
    }
    FN void ask(int step) const {
        if (blocks) return;
        int warps = blockDim.x >> 5, all = gridDim.x * warps;
        int i = blockIdx.x * warps + (threadIdx.x >> 5) + step * all;
        for (; i < count; i += steps * all) ask_early(at + i * 32 + (threadIdx.x & 31));
    }
};
// For kernels that bring weights: this block's number among those that make the result. The others
// are done.
#define OWN_BLOCK                                                                                \
    u32 block = blockIdx.x;                                                                      \
    if (EARLY) {                                                                                 \
        if (block < ahead.blocks) return ahead.read();                                           \
        block -= ahead.blocks;                                                                   \
    }

// ---- Products. A block makes MB x NB tiles, and its KS warps share the columns of A and B: one
// warp alone would mostly wait for the memory.

template <int MB, int NB, int KS> struct Parts {
    float c[KS][MB * 2 * NB * 4][32];
    float s[KS][2 * MB][32];
};

struct Place { // which tiles this block makes
    int m, n;
    FN Place(int MB, int NB, int mt, u32 block = blockIdx.x) {
        int rows = (mt + MB - 1) / MB;
        m = block % rows * MB;
        n = block / rows * NB;
    }
};

FN float square(u32 w) { return low(w) * low(w) + high(w) * high(w); }

// A tile of A times the norm's weight for its columns.
FN uint4 weighed(uint4 v, const float *w) {
    w += 2 * (threadIdx.x & 3);
    v.x = pack(w[0] * low(v.x), w[1] * high(v.x)), v.y = pack(w[0] * low(v.y), w[1] * high(v.y));
    v.z = pack(w[8] * low(v.z), w[9] * high(v.z)), v.w = pack(w[8] * low(v.w), w[9] * high(v.w));
    return v;
}

// c = A B'. With `eps`, the rows of c are scaled as if those of A had unit mean square. `weight` is
// the norm's weight for the columns of A, unless B has it in it already.
// Only warp 0 returns true, with the result in c. P tiles are always on their way while others
// are multiplied.
template <int P, bool EARLY = false, int MB, int NB, int KS, class Weight>
FN bool product(Parts<MB, NB, KS> &part, float (&c)[MB][2 * NB][4], const uint4 *A, const Weight *B,
                Place at, int mt, int nt, int kt, const float *weight = nullptr, float eps = 0,
                Ahead ahead = {}) {
    int t = threadIdx.x & 31, warp = threadIdx.x >> 5;
    int k0 = kt * warp / KS, k1 = kt * (warp + 1) / KS;
    float s[2 * MB];
    const bool late = eps > 0;
    for (int i = 0; i < 2 * MB; i++) s[i] = 0;
    for (int i = 0; i < MB; i++)
        for (int j = 0; j < 2 * NB; j++)
            for (int v = 0; v < 4; v++) c[i][j][v] = 0;
    uint4 a[P][MB];
    decltype(take(B, 0, 0, 0, 0)) b[P][NB] = {};
    u32 low_end[NB];
    for (int j = 0; j < NB; j++) low_end[j] = least(B, nt, kt, at.n + j);
    const uint4 none = make_uint4(0, 0, 0, 0);
#define FETCH(p, k)                                                                              \
    {                                                                                            \
        for (int i = 0; i < MB; i++)                                                             \
            a[p][i] = at.m + i < mt ? A[((at.m + i) * kt + (k)) * 32 + t] : none;                \
        for (int j = 0; j < NB; j++)                                                             \
            if (at.n + j < nt) b[p][j] = take(B, at.n + j, k, kt, t);                            \
    }
#pragma unroll
    for (int p = 0; p < P; p++)
        if (k0 + p < k1) FETCH(p, k0 + p)
    ahead.steps = max((k1 - k0) >> 3, 1);
    for (int k = k0; k < k1; k += P) {
        if (EARLY && !(k - k0 & 7)) ahead.ask((k - k0) >> 3);
#pragma unroll
        for (int p = 0; p < P; p++)
            if (k + p < k1) {
                uint4 y[NB];
#pragma unroll
                for (int j = 0; j < NB; j++) y[j] = whole(b[p][j], low_end[j]);
#pragma unroll
                for (int i = 0; i < MB; i++) {
                    uint4 v = a[p][i];
                    if (late)
                        s[2 * i] += square(v.x) + square(v.z), s[2 * i + 1] += square(v.y) + square(v.w);
                    if (weight) v = weighed(v, weight + (k + p) * 16);
#pragma unroll
                    for (int j = 0; j < NB; j++) tile_product(&c[i][2 * j], v, y[j]);
                }
                if (k + p + P < k1) FETCH(p, k + p + P)
            }
    }
    if (late)
        for (int i = 0; i < 2 * MB; i++) part.s[warp][i][t] = row_sum(s[i]);
    if (KS == 1 && !late) return true;
    for (int i = 0; i < MB; i++)
        for (int j = 0; j < 2 * NB; j++)
            for (int v = 0; v < 4; v++) part.c[warp][(i * 2 * NB + j) * 4 + v][t] = c[i][j][v];
    __syncthreads();
    if (warp) return false;
    for (int i = 0; i < MB; i++)
        for (int j = 0; j < 2 * NB; j++)
            for (int v = 0; v < 4; v++)
                for (int w = 1; w < KS; w++) c[i][j][v] += part.c[w][(i * 2 * NB + j) * 4 + v][t];
    if (late)
        for (int i = 0; i < 2 * MB; i++) {
            float x = 0;
            for (int w = 0; w < KS; w++) x += part.s[w][i][t];
            x = 1.0f / sqrtf(x / (kt * 16) + eps);
            for (int j = 0; j < 2 * NB; j++)
                for (int v = 0; v < 2; v++) c[i / 2][j][2 * (i & 1) + v] *= x;
        }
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
template <bool SILU, int MB, int NB, int KS, bool EARLY>
FN void up(const uint4 *A, const uint4 *B, const float *norm, const float *bias, uint4 *out, int mt,
           int nt, int kt, float eps, Ahead ahead) {
    OWN_BLOCK
    __shared__ Parts<MB, NB, KS> part;
    Place at(MB, NB, mt, block);
    float c[MB][2 * NB][4];
    if (!product<MB * NB < 4 ? 4 : 2, EARLY>(part, c, A, B, at, mt, nt, kt, norm, eps, ahead)) return;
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

template <int MB, int NB, int KS, bool EARLY>
FN void add(const uint4 *A, const uint4 *B, const float *bias, uint4 *x, float scale, int mt,
            int nt, int kt, Ahead ahead) {
    OWN_BLOCK
    __shared__ Parts<MB, NB, KS> part;
    Place at(MB, NB, mt, block);
    float c[MB][2 * NB][4];
    if (!product<MB * NB < 4 ? 4 : 2, EARLY>(part, c, A, B, at, mt, nt, kt, nullptr, 0, ahead)) return;
    for (int i = 0; i < MB && at.m + i < mt; i++)
        for (int j = 0; j < NB && at.n + j < nt; j++) {
            add_bias(&c[i][2 * j], bias, at.n + j);
            add_tile(&c[i][2 * j], &x[((at.m + i) * nt + at.n + j) * 32 + threadIdx.x], scale);
        }
}

// ---- The same products in tall blocks. A block makes several tiles of rows, or all, and every warp
// has MB x NB tiles of its own over all columns of A and B. The warps ask for the same tiles at about
// the same time, so the first of them brings each tile to the block's own cache. That reads far
// less from the card's shared cache, whose speed is the limit once there are many rows.

// The last number of such a shape has five digits: 2 to ask for weights 8 tiles early or 1 not to,
// then D, W, KS and P, the tiles that a warp has on their way.
// D warps down (0: as many as there are rows), W across, and KS that share the columns of A and B.
template <int MB, int NB, int D, int W, int KS> struct Team {
    static const int DOWN = D ? D : (13 + MB - 1) / MB, OTHERS = KS > 1 ? KS - 1 : 1;
    float c[OTHERS][KS > 1 ? W * DOWN : 1][MB * 2 * NB * 4][32];
    float s[OTHERS][KS > 1 ? W * DOWN : 1][2 * MB][32];
};

struct Spot { // which tiles this warp makes
    int m, n, k, own;
    bool scout; // the one that asks for the weights early
    FN Spot(int MB, int NB, int D, int W, int mt, u32 block = blockIdx.x) {
        int warp = threadIdx.x >> 5, down = D ? D : (mt + MB - 1) / MB;
        int rows = (mt + MB * down - 1) / (MB * down);
        own = warp % (down * W), k = warp / (down * W);
        m = (block % rows * down + own % down) * MB;
        n = (block / rows * W + own / down) * NB;
        scout = m == 0;
    }
};

// c = A B'. With `eps`, the rows of c are scaled as if those of A had unit mean square. True for
// the warps that have the result.
template <int F, int P, int MB, int NB, int KS, bool EARLY = false, class T, class Weight>
FN bool tall(T &team, float (&c)[MB][2 * NB][4], const uint4 *A, const Weight *B, Spot at, int mt,
             int nt, int kt, float eps = 0, const float *weight = nullptr, Ahead ahead = {}) {
    int t = threadIdx.x & 31, k0 = kt * at.k / KS, k1 = kt * (at.k + 1) / KS;
    const uint4 none = make_uint4(0, 0, 0, 0);
    float s[2 * MB];
    for (int i = 0; i < 2 * MB; i++) s[i] = 0;
    for (int i = 0; i < MB; i++)
        for (int j = 0; j < 2 * NB; j++)
            for (int v = 0; v < 4; v++) c[i][j][v] = 0;
    const bool scout = F && at.scout;
    if (scout)
        for (int k = k0 + P; k < min(k0 + F, k1); k++)
#pragma unroll
            for (int j = 0; j < NB; j++) ask_tile(B, at.n + j, k, kt, t);
    uint4 a[P][MB];
    decltype(take(B, 0, 0, 0, 0)) b[P][NB] = {};
    u32 low_end[NB];
    for (int j = 0; j < NB; j++) low_end[j] = least(B, nt, kt, at.n + j);
#pragma unroll
    for (int p = 0; p < P; p++)
        if (k0 + p < k1) FETCH(p, k0 + p)
    ahead.steps = max((k1 - k0) >> 3, 1);
    for (int k = k0; k < k1; k += P) {
        if (EARLY && !(k - k0 & 7)) ahead.ask((k - k0) >> 3);
#pragma unroll
        for (int p = 0; p < P; p++)
            if (k + p < k1) {
                uint4 y[NB];
#pragma unroll
                for (int j = 0; j < NB; j++) y[j] = whole(b[p][j], low_end[j]);
#pragma unroll
                for (int i = 0; i < MB; i++) {
                    uint4 v = a[p][i];
                    if (eps > 0)
                        s[2 * i] += square(v.x) + square(v.z), s[2 * i + 1] += square(v.y) + square(v.w);
                    if (weight) v = weighed(v, weight + (k + p) * 16);
#pragma unroll
                    for (int j = 0; j < NB; j++) tile_product(&c[i][2 * j], v, y[j]);
                }
                if (scout && k + p + F < k1)
#pragma unroll
                    for (int j = 0; j < NB; j++) ask_tile(B, at.n + j, k + p + F, kt, t);
                if (k + p + P < k1) FETCH(p, k + p + P)
            }
    }
    if (KS > 1) {
        if (at.k) {
            for (int i = 0; i < MB; i++)
                for (int j = 0; j < 2 * NB; j++)
                    for (int v = 0; v < 4; v++)
                        team.c[at.k - 1][at.own][(i * 2 * NB + j) * 4 + v][t] = c[i][j][v];
            for (int i = 0; i < 2 * MB; i++) team.s[at.k - 1][at.own][i][t] = s[i];
        }
        __syncthreads();
        if (at.k) return false;
        for (int w = 0; w < KS - 1; w++) {
            for (int i = 0; i < MB; i++)
                for (int j = 0; j < 2 * NB; j++)
                    for (int v = 0; v < 4; v++)
                        c[i][j][v] += team.c[w][at.own][(i * 2 * NB + j) * 4 + v][t];
            for (int i = 0; i < 2 * MB; i++) s[i] += team.s[w][at.own][i][t];
        }
    }
    if (eps > 0)
        for (int i = 0; i < 2 * MB; i++) {
            float x = 1.0f / sqrtf(row_sum(s[i]) / (kt * 16) + eps);
            for (int j = 0; j < 2 * NB; j++)
                for (int v = 0; v < 2; v++) c[i / 2][j][2 * (i & 1) + v] *= x;
        }
    return true;
}

template <bool SILU, int F, int P, int MB, int NB, int D, int W, int KS, bool EARLY>
FN void tall_up(const uint4 *A, const uint4 *B, const float *bias, uint4 *out, int mt, int nt,
                int kt, float eps, Ahead ahead) {
    OWN_BLOCK
    __shared__ Team<MB, NB, D, W, KS> team;
    Spot at(MB, NB, D, W, mt, block);
    float c[MB][2 * NB][4];
    if (!tall<F, P, MB, NB, KS, EARLY>(team, c, A, B, at, mt, nt, kt, eps, nullptr, ahead)) return;
    for (int i = 0; i < MB && at.m + i < mt; i++) {
        for (int j = 0; j < NB; j++) add_bias(&c[i][2 * j], bias, at.n + j);
        for (int j = 0; j < NB; j += 2)
            out[((at.m + i) * (nt / 2) + (at.n + j) / 2) * 32 + (threadIdx.x & 31)] =
                gated_tile<SILU>(&c[i][2 * j]);
    }
}

template <int F, int P, int MB, int NB, int D, int W, int KS, bool EARLY>
FN void tall_add(const uint4 *A, const uint4 *B, const float *bias, uint4 *x, float scale, int mt,
                 int nt, int kt, Ahead ahead) {
    OWN_BLOCK
    __shared__ Team<MB, NB, D, W, KS> team;
    Spot at(MB, NB, D, W, mt, block);
    float c[MB][2 * NB][4];
    if (!tall<F, P, MB, NB, KS, EARLY>(team, c, A, B, at, mt, nt, kt, 0, nullptr, ahead)) return;
    for (int i = 0; i < MB && at.m + i < mt; i++)
        for (int j = 0; j < NB && at.n + j < nt; j++) {
            add_bias(&c[i][2 * j], bias, at.n + j);
            add_tile(&c[i][2 * j], &x[((at.m + i) * nt + at.n + j) * 32 + (threadIdx.x & 31)], scale);
        }
}


// ---- The same once more, for long phrases. Here arithmetic is most of the time, so these shapes give
// every one of the card's 36 processors the same work, and each of its 4 parts the same number of
// warps. A tile of B is asked for as soon as the last one in its place is used, and not only after all
// products of a step. What the end needs is read in one go. These kernels bring no weights for others.
//
// Their last number is 50000 more than its five digits, which mean the same as above.

template <bool NORM, int KS, int OWN, int MB> struct Sizes { // of the rows, for their norm
    float s[KS > 1 ? KS - 1 : 1][KS > 1 ? OWN : 1][2 * MB][32];
};
template <int KS, int OWN, int MB> struct Sizes<false, KS, OWN, MB> {};
template <int MB, int NB, int D, int W, int KS, bool NORM = true>
struct Crew : Sizes<NORM, KS, W *(D ? D : (13 + MB - 1) / MB), MB> {
    float4 c[KS > 1 ? KS - 1 : 1][KS > 1 ? W * (D ? D : (13 + MB - 1) / MB) : 1][MB * 2 * NB][32];
};
template <int F, int P, int MB, int NB, int KS, bool NORM, class T>
FN bool long_product(T &crew, float (&c)[MB][2 * NB][4], const uint4 *A, const uint4 *B, Spot at, int mt,
                     int nt, int kt, float eps) {
    int t = threadIdx.x & 31, k0 = kt * at.k / KS, k1 = kt * (at.k + 1) / KS;
    float s[2 * MB];
    for (int i = 0; i < 2 * MB; i++) s[i] = 0;
    for (int i = 0; i < MB; i++)
        for (int j = 0; j < 2 * NB; j++)
            for (int v = 0; v < 4; v++) c[i][j][v] = 0;
    const uint4 *Ai = A + (at.m * kt * 32 + t), *Bj = B + (at.n * kt * 32 + t);
    const bool scout = F && at.scout;
    if (scout)
        for (int k = k0 + P; k < min(k0 + F, k1); k++)
            for (int j = 0; j < NB; j++) ask_early(Bj + (j * kt + k) * 32);
    uint4 a[P][MB], b[P][NB];
    const uint4 none = make_uint4(0, 0, 0, 0);
#define GET_A(p, k)                                                                              \
    for (int i = 0; i < MB; i++) a[p][i] = i == 0 || at.m + i < mt ? Ai[(i * kt + (k)) * 32] : none;
#pragma unroll
    for (int p = 0; p < P; p++)
        if (k0 + p < k1)
            for (int j = 0; j < NB; j++)
                b[p][j] = j == 0 || at.n + j < nt ? Bj[(j * kt + k0 + p) * 32] : none;
#pragma unroll
    for (int p = 0; p < P; p++)
        if (k0 + p < k1) GET_A(p, k0 + p)
    for (int k = k0; k < k1; k += P) {
#pragma unroll
        for (int p = 0; p < P; p++)
            if (k + p < k1) {
                if (NORM)
#pragma unroll
                    for (int i = 0; i < MB; i++)
                        s[2 * i] += square(a[p][i].x) + square(a[p][i].z),
                            s[2 * i + 1] += square(a[p][i].y) + square(a[p][i].w);
#pragma unroll
                for (int j = 0; j < NB; j++) {
#pragma unroll
                    for (int i = 0; i < MB; i++) tile_product(&c[i][2 * j], a[p][i], b[p][j]);
                    if (k + p + P < k1 && (j == 0 || at.n + j < nt))
                        b[p][j] = Bj[(j * kt + k + p + P) * 32];
                    if (scout && k + p + F < k1) ask_early(Bj + (j * kt + k + p + F) * 32);
                }
                if (k + p + P < k1) GET_A(p, k + p + P)
            }
    }
    if (KS > 1) {
        if (at.k) {
            for (int i = 0; i < MB; i++)
                for (int j = 0; j < 2 * NB; j++)
                    crew.c[at.k - 1][at.own][i * 2 * NB + j][t] =
                        make_float4(c[i][j][0], c[i][j][1], c[i][j][2], c[i][j][3]);
            if constexpr (NORM)
                for (int i = 0; i < 2 * MB; i++) crew.s[at.k - 1][at.own][i][t] = s[i];
        }
        __syncthreads();
        if (at.k) return false;
        for (int w = 0; w < KS - 1; w++) {
            for (int i = 0; i < MB; i++)
                for (int j = 0; j < 2 * NB; j++) {
                    float4 x = crew.c[w][at.own][i * 2 * NB + j][t];
                    c[i][j][0] += x.x, c[i][j][1] += x.y, c[i][j][2] += x.z, c[i][j][3] += x.w;
                }
            if constexpr (NORM)
                for (int i = 0; i < 2 * MB; i++) s[i] += crew.s[w][at.own][i][t];
        }
    }
    if (NORM && eps > 0) // the guess layer has its norm elsewhere
        for (int i = 0; i < 2 * MB; i++) {
            float x = 1.0f / sqrtf(row_sum(s[i]) / (kt * 16) + eps);
            for (int j = 0; j < 2 * NB; j++)
                for (int v = 0; v < 2; v++) c[i / 2][j][2 * (i & 1) + v] *= x;
        }
    return true;
}
// What the end needs from the card's memory is read in one go, and nothing is written before.
template <int MB, int NB> FN void add_bias_to_all(float (&c)[MB][2 * NB][4], const float *bias, int n) {
    float2 b[2 * NB];
    const float2 *from = (const float2 *)bias + n * 8 + (threadIdx.x & 3);
#pragma unroll
    for (int j = 0; j < 2 * NB; j++) b[j] = from[j * 4];
#pragma unroll
    for (int i = 0; i < MB; i++)
#pragma unroll
        for (int j = 0; j < 2 * NB; j++)
            c[i][j][0] += b[j].x, c[i][j][1] += b[j].y, c[i][j][2] += b[j].x, c[i][j][3] += b[j].y;
}
template <bool SILU, int F, int P, int MB, int NB, int D, int W, int KS>
FN void long_up(const uint4 *A, const uint4 *B, const float *bias, uint4 *out, int mt, int nt, int kt,
                float eps) {
    __shared__ Crew<MB, NB, D, W, KS> crew;
    Spot at(MB, NB, D, W, mt);
    if (at.m >= mt) {
        if (KS > 1) __syncthreads();
        return;
    }
    float c[MB][2 * NB][4];
    if (!long_product<F, P, MB, NB, KS, true>(crew, c, A, B, at, mt, nt, kt, eps)) return;
    add_bias_to_all<MB, NB>(c, bias, at.n);
    for (int i = 0; i < MB && at.m + i < mt; i++)
        for (int j = 0; j < NB; j += 2)
            out[((at.m + i) * (nt / 2) + (at.n + j) / 2) * 32 + (threadIdx.x & 31)] =
                gated_tile<SILU>(&c[i][2 * j]);
}
template <int F, int P, int MB, int NB, int D, int W, int KS>
FN void long_add(const uint4 *A, const uint4 *B, const float *bias, uint4 *x, float scale, int mt, int nt,
                 int kt) {
    __shared__ Crew<MB, NB, D, W, KS, false> crew;
    Spot at(MB, NB, D, W, mt);
    if (at.m >= mt) {
        if (KS > 1) __syncthreads();
        return;
    }
    float c[MB][2 * NB][4];
    if (!long_product<F, P, MB, NB, KS, false>(crew, c, A, B, at, mt, nt, kt, 0)) return;
    uint4 old[MB][NB];
    x += (at.m * nt + at.n) * 32 + (threadIdx.x & 31);
#pragma unroll
    for (int i = 0; i < MB; i++)
        if (at.m + i < mt)
#pragma unroll
            for (int j = 0; j < NB; j++) old[i][j] = x[(i * nt + j) * 32];
    add_bias_to_all<MB, NB>(c, bias, at.n);
#pragma unroll
    for (int i = 0; i < MB; i++)
        if (at.m + i < mt)
#pragma unroll
            for (int j = 0; j < NB; j++) {
                add_tile(&c[i][2 * j], &old[i][j], scale);
                x[(i * nt + j) * 32] = old[i][j];
            }
}

// ---- Every shape of a block that model.rs may choose from. A last number of 100000 more than usual is
// for kernels that bring weights for the next ones.

template <bool SILU, int MB, int NB, int K>
FN void any_up(const uint4 *A, const uint4 *B, const float *norm, const float *bias, uint4 *out, int mt,
               int nt, int kt, float eps, Ahead ahead) {
    const bool EARLY = K >= 100000;
    const int C = K % 100000;
    if constexpr (C >= 50000)
        long_up<SILU, C / 10000 * 8 - 48, C % 10, MB, NB, C / 1000 % 10, C / 100 % 10, C / 10 % 10>(
            A, B, bias, out, mt, nt, kt, eps);
    else if constexpr (C < 10000)
        up<SILU, MB, NB, C, EARLY>(A, B, norm, bias, out, mt, nt, kt, eps, ahead);
    else
        tall_up<SILU, C / 10000 * 8 - 8, C % 10, MB, NB, C / 1000 % 10, C / 100 % 10, C / 10 % 10,
                EARLY>(A, B, bias, out, mt, nt, kt, eps, ahead);
}

template <int MB, int NB, int K>
FN void any_add(const uint4 *A, const uint4 *B, const float *bias, uint4 *x, float scale, int mt,
                int nt, int kt, Ahead ahead) {
    const bool EARLY = K >= 100000;
    const int C = K % 100000;
    if constexpr (C >= 50000)
        long_add<C / 10000 * 8 - 48, C % 10, MB, NB, C / 1000 % 10, C / 100 % 10, C / 10 % 10>(
            A, B, bias, x, scale, mt, nt, kt);
    else if constexpr (C < 10000)
        add<MB, NB, C, EARLY>(A, B, bias, x, scale, mt, nt, kt, ahead);
    else
        tall_add<C / 10000 * 8 - 8, C % 10, MB, NB, C / 1000 % 10, C / 100 % 10, C / 10 % 10, EARLY>(
            A, B, bias, x, scale, mt, nt, kt, ahead);
}

#define UP_KERNELS(WHAT, M, N, K)                                                                \
    WHAT feed_up_##M##_##N##_##K(const uint4 *A, const uint4 *B, const float *w, const float *b, \
                                 uint4 *o, int mt, int nt, int kt, float e, const uint4 *next,   \
                                 int count, int blocks) {                                        \
        any_up<true, M, N, K>(A, B, w, b, o, mt, nt, kt, e, {next, count, blocks});              \
    }                                                                                            \
    WHAT conv_up_##M##_##N##_##K(const uint4 *A, const uint4 *B, const float *w, const float *b, \
                                 uint4 *o, int mt, int nt, int kt, float e, const uint4 *next,   \
                                 int count, int blocks) {                                        \
        any_up<false, M, N, K>(A, B, w, b, o, mt, nt, kt, e, {next, count, blocks});             \
    }
#define ADD_KERNELS(WHAT, M, N, K)                                                               \
    WHAT add_to_##M##_##N##_##K(const uint4 *A, const uint4 *B, const float *b, uint4 *x,        \
                                float s, int mt, int nt, int kt, const uint4 *next, int count,   \
                                int blocks) {                                                    \
        any_add<M, N, K>(A, B, b, x, s, mt, nt, kt, {next, count, blocks});                      \
    }
#define KERNELS(M, N, K) UP_KERNELS(KERNEL, M, N, K) ADD_KERNELS(KERNEL, M, N, K)
#define SLIM(N) extern "C" __global__ __maxnreg__(N) void
KERNELS(1, 2, 4) KERNELS(1, 2, 8) KERNELS(1, 4, 4) KERNELS(2, 2, 4) KERNELS(2, 2, 8)
KERNELS(2, 4, 2) KERNELS(4, 2, 4) KERNELS(4, 4, 2)
UP_KERNELS(KERNEL, 2, 2, 62422) ADD_KERNELS(KERNEL, 1, 2, 73242) ADD_KERNELS(KERNEL, 2, 2, 72232)
ADD_KERNELS(KERNEL, 1, 2, 75222)

// With a limit for the numbers that a thread has at hand. A few more would mean that fewer blocks fit
// into a processor at once, and the compiler does not know that.
UP_KERNELS(SLIM(96), 1, 2, 100004) UP_KERNELS(SLIM(96), 2, 2, 100004)
UP_KERNELS(SLIM(72), 1, 2, 112142) UP_KERNELS(SLIM(72), 1, 4, 112121)
UP_KERNELS(SLIM(72), 1, 2, 120112)
ADD_KERNELS(SLIM(80), 1, 2, 100004) ADD_KERNELS(SLIM(80), 1, 2, 100008)
ADD_KERNELS(SLIM(80), 2, 2, 100004) ADD_KERNELS(SLIM(72), 1, 2, 112142)
UP_KERNELS(SLIM(64), 1, 2, 60412) UP_KERNELS(SLIM(72), 1, 4, 60211) UP_KERNELS(SLIM(96), 1, 4, 65222)

template <class Weight>
FN void multiply(const uint4 *A, const Weight *B, const float *bias, uint4 *out, int mt, int nt,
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
KERNEL multiply_whole(const uint4 *A, const uint4 *B, const float *bias, uint4 *out, int mt, int nt,
                      int kt) {
    multiply(A, B, bias, out, mt, nt, kt);
}
KERNEL multiply_thin(const uint4 *A, const u32 *B, const float *bias, uint4 *out, int mt, int nt,
                     int kt) {
    multiply(A, B, bias, out, mt, nt, kt);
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
#pragma unroll
    for (int j = 0; j < 2 * D; j++)
#pragma unroll
        for (int v = 0; v < 4; v++) {
            c[j][v] = rounded(c[j][v]);
            s[v >> 1] += c[j][v] * c[j][v];
        }
    for (int h = 0; h < 2; h++) s[h] = 1.0f / sqrtf(row_sum(s[h]) / (D * 16) + eps);
#pragma unroll
    for (int j = 0; j < 2 * D; j++)
#pragma unroll
        for (int v = 0; v < 4; v++)
            c[j][v] = rounded(weight[j * 8 + 2 * q + (v & 1)] * rounded(c[j][v] * s[v >> 1]));
    if (!turns) return;
#pragma unroll
    for (int j = 0; j < D; j++)
#pragma unroll
        for (int v = 0; v < 4; v++) {
            const float *w = turns + (v >> 1 ? pos1 : pos0) * D * 16 + j * 8 + 2 * q + (v & 1);
            float x = c[j][v], y = c[j + D][v], cs = w[0], sn = w[D * 8];
            c[j][v] = rounded(rounded(x * cs) + rounded(-y * sn));
            c[j + D][v] = rounded(rounded(y * cs) + rounded(x * sn));
        }
}

// What comes after the product: norm and turn for questions and keys, values as they are.
template <int MB>
FN void finish_heads(float (&c)[MB][12][4], int m0, int n, const float *weight, const float *turns,
                     uint4 *out, uint4 *values, int mt, float eps) {
    const int D = 6, across = 48;
    int t = threadIdx.x & 31, g = t >> 2, q = t & 3;
    for (int i = 0; i < MB && m0 + i < mt; i++) {
        int m = m0 + i, pos = m * 16 + g;
        if (n < 2 * across) {
            head_norm<D>(c[i], weight + n * 16, eps, turns, pos, pos + 8);
            for (int j = 0; j < D; j++)
                out[(m * 2 * across + n + j) * 32 + t] = tile_of(&c[i][2 * j]);
            continue;
        }
        for (int j = 0; j < 2 * D; j++)
            for (int v = 0; v < 4; v++) {
                int row = g + 8 * (v >> 1), col = (j & 1) * 8 + 2 * q + (v & 1);
                int to = ((n - 2 * across + (j >> 1)) * mt + m) * 32 + (col & 7) * 4 + (row & 7) / 2;
                ((u16 *)values)[(to * 4 + (col >> 3) + 2 * (row >> 3)) * 2 + (row & 1)] =
                    round16(c[i][j][v]);
            }
    }
}
// Norm, then questions, keys and values of whole heads. `weight` has one row of D * 16 numbers
// for each head of questions and keys. Values get their rows and columns swapped.
template <int MB, int KS, bool EARLY>
FN void ear_heads(const uint4 *A, const uint4 *B, const float *norm, const float *weight,
                  const float *turns, uint4 *out, uint4 *values, int mt, float eps, Ahead ahead) {
    const int D = 6, across = 48;
    OWN_BLOCK
    __shared__ Parts<MB, D, KS> part;
    Place at(MB, D, mt, block);
    float c[MB][2 * D][4];
    if (!product<2, EARLY>(part, c, A, B, at, mt, 3 * across, across, norm, eps, ahead)) return;
    finish_heads<MB>(c, at.m, at.n, weight, turns, out, values, mt, eps);
}
template <int F, int P, int MB, int D_, int W, int KS>
FN void long_heads(const uint4 *A, const uint4 *B, const float *weight, const float *turns, uint4 *out,
                   uint4 *values, int mt, float eps) {
    const int D = 6, across = 48;
    __shared__ Crew<MB, D, D_, W, KS> crew;
    Spot at(MB, D, D_, W, mt);
    if (at.m >= mt) {
        if (KS > 1) __syncthreads();
        return;
    }
    float c[MB][2 * D][4];
    if (!long_product<F, P, MB, D, KS, true>(crew, c, A, B, at, mt, 3 * across, across, eps)) return;
    finish_heads<MB>(c, at.m, at.n, weight, turns, out, values, mt, eps);
}
template <int F, int P, int MB, int D_, int KS, bool EARLY>
FN void tall_heads(const uint4 *A, const uint4 *B, const float *norm, const float *weight,
                  const float *turns, uint4 *out, uint4 *values, int mt, float eps, Ahead ahead) {
    const int D = 6, across = 48;
    OWN_BLOCK
    __shared__ Team<MB, D, D_, 1, KS> team;
    Spot at(MB, D, D_, 1, mt, block);
    float c[MB][2 * D][4];
    if (!tall<F, P, MB, D, KS, EARLY>(team, c, A, B, at, mt, 3 * across, across, eps, nullptr, ahead)) return;
    finish_heads<MB>(c, at.m, at.n, weight, turns, out, values, mt, eps);
}
template <int M, int K>
FN void any_heads(const uint4 *A, const uint4 *B, const float *norm, const float *weight,
                  const float *turns, uint4 *out, uint4 *values, int mt, float eps, Ahead ahead) {
    const bool EARLY = K >= 100000;
    const int C = K % 100000;
    if constexpr (C >= 50000)
        long_heads<C / 10000 * 8 - 48, C % 10, M, C / 1000 % 10, C / 100 % 10, C / 10 % 10>(
            A, B, weight, turns, out, values, mt, eps);
    else if constexpr (C < 10000)
        ear_heads<M, C, EARLY>(A, B, norm, weight, turns, out, values, mt, eps, ahead);
    else
        tall_heads<C / 10000 * 8 - 8, C % 10, M, C / 1000 % 10, C / 10 % 10, EARLY>(
            A, B, norm, weight, turns, out, values, mt, eps, ahead);
}
#define HEADS(WHAT, M, K)                                                                        \
    WHAT ear_heads_##M##_6_##K(const uint4 *A, const uint4 *B, const float *n, const float *w,   \
                               const float *turns, uint4 *o, uint4 *v, int mt, float eps,        \
                               const uint4 *next, int count, int blocks) {                       \
        any_heads<M, K>(A, B, n, w, turns, o, v, mt, eps, {next, count, blocks});                \
    }
HEADS(KERNEL, 1, 1) HEADS(KERNEL, 1, 2) HEADS(KERNEL, 1, 4) HEADS(KERNEL, 1, 100004)
HEADS(SLIM(122), 1, 112122) HEADS(KERNEL, 1, 63222) HEADS(KERNEL, 1, 64122) HEADS(KERNEL, 1, 65212)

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

// The two for long phrases.
template <int D, int KS>
FN void long_multiply(const uint4 *A, const uint4 *B, const float *bias, uint4 *out, int mt, int nt,
                      int kt) {
    __shared__ Crew<2, 2, D, 2, KS, false> crew;
    Spot at(2, 2, D, 2, mt);
    if (at.m >= mt || at.n >= nt) {
        if (KS > 1) __syncthreads();
        return;
    }
    float c[2][4][4];
    if (!long_product<0, 2, 2, 2, KS, false>(crew, c, A, B, at, mt, nt, kt, 0)) return;
    if (bias) add_bias_to_all<2, 2>(c, bias, at.n);
    for (int i = 0; i < 2 && at.m + i < mt; i++)
        for (int j = 0; j < 2 && at.n + j < nt; j++)
            out[((at.m + i) * nt + at.n + j) * 32 + (threadIdx.x & 31)] = tile_of(&c[i][2 * j]);
}
// Blocks of 4 x 4 tiles, with 12 warps.
KERNEL long_multiply(const uint4 *A, const uint4 *B, const float *bias, uint4 *out, int mt, int nt,
                     int kt) {
    long_multiply<2, 3>(A, B, bias, out, mt, nt, kt);
}
// Blocks of 8 x 4 tiles, with 8 warps.
KERNEL long_values(const uint4 *A, const uint4 *B, const float *bias, uint4 *out, int mt, int nt,
                   int kt) {
    long_multiply<4, 1>(A, B, bias, out, mt, nt, kt);
}
// A block makes one head for D x 16 rows (0: for all), with a warp for each 16.
template <int D>
FN void long_keys(const uint4 *A, const uint4 *B, const float *w, uint4 *o, int mt, int nt, int kt,
                  float eps) {
    __shared__ Crew<1, 8, D, 1, 1, false> crew;
    Spot at(1, 8, D, 1, mt);
    if (at.m >= mt) return;
    float c[1][16][4];
    long_product<0, 1, 1, 8, 1, false>(crew, c, A, B, at, mt, nt, kt, 0);
    head_norm<8>(c[0], w + at.n * 16, eps, nullptr, 0, 0);
    for (int j = 0; j < 8; j++)
        o[(at.m * nt + at.n + j) * 32 + (threadIdx.x & 31)] = tile_of(&c[0][2 * j]);
}
SLIM(168) long_keys_whole(const uint4 *A, const uint4 *B, const float *w, uint4 *o, int mt, int nt,
                          int kt, float eps) {
    long_keys<0>(A, B, w, o, mt, nt, kt, eps);
}
SLIM(168) long_keys_pairs(const uint4 *A, const uint4 *B, const float *w, uint4 *o, int mt, int nt,
                          int kt, float eps) {
    long_keys<2>(A, B, w, o, mt, nt, kt, eps);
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
// `ready` finishes the questions.
template <int D, class Ready, class Value, class Find, class See>
FN void attention(Sums<D> &sums, const uint4 *Q, const uint4 *K, int kstride, const uint4 *V,
                  uint4 *out, Ready ready, Value value, Find find, See see) {
    int t = threadIdx.x & 31, warp = threadIdx.x >> 5, q = t & 3;
    float scale = 1.0f / sqrtf(D * 16.0f), o[2 * D][4], s[2] = {0, 0};
    uint4 ask[D];
    for (int d = 0; d < D; d++) {
        ask[d] = Q[d * 32 + t];
        for (int v = 0; v < 4; v++) o[2 * d][v] = o[2 * d + 1][v] = 0;
    }
    ready(ask);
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
                 V + h * 6 * mt * 32, out + (m * 48 + h * 6) * 32, [](uint4 *) {},
                 [=](int d, int j) { return d * mt + j; },
                 [=](int j) { return j < mt ? j : -1; }, [=](int, int key) { return key < frames; });
}

// The same for long phrases: a block answers R x 16 questions, so that keys and values come once for all
// of them, and KS warps share the keys of each 16.
template <int R, int KS>
FN void long_attention(const uint4 *QK, const uint4 *V, uint4 *out, int mt, const Counts *n) {
    const int D = 6;
    __shared__ float4 others[KS > 1 ? KS - 1 : 1][R][2 * D][32];
    __shared__ float sizes[KS > 1 ? KS - 1 : 1][R][2][32];
    int t = threadIdx.x & 31, q = t & 3, row = (threadIdx.x >> 5) % R, part = (threadIdx.x >> 5) / R;
    int groups = (mt + R - 1) / R, m = blockIdx.x % groups * R + row, head = blockIdx.x / groups;
    int frames = n->heard, j0 = mt * part / KS, j1 = mt * (part + 1) / KS;
    if (m >= mt) return;
    const uint4 *Q = QK + (m * 96 + head * 6) * 32 + t, *K = QK + (48 + head * 6) * 32 + t;
    V += head * 6 * mt * 32 + t;
    const float scale = 1.0f / sqrtf(D * 16.0f);
    float o[2 * D][4], s[2] = {0, 0};
    uint4 ask[D], k[D], w[D];
#pragma unroll
    for (int d = 0; d < D; d++) {
        ask[d] = Q[d * 32];
        for (int v = 0; v < 4; v++) o[2 * d][v] = o[2 * d + 1][v] = 0;
    }
#pragma unroll
    for (int d = 0; d < D; d++) k[d] = K[(j0 * 96 + d) * 32], w[d] = V[(d * mt + j0) * 32];
    for (int j = j0; j < j1; j++) {
        float p[2][4] = {};
#pragma unroll
        for (int d = 0; d < D; d++) tile_product(p, ask[d], k[d]);
        if (j + 1 < j1)
#pragma unroll
            for (int d = 0; d < D; d++) k[d] = K[((j + 1) * 96 + d) * 32];
#pragma unroll
        for (int h = 0; h < 2; h++)
#pragma unroll
            for (int v = 0; v < 4; v++) {
                int key = j * 16 + h * 8 + 2 * q + (v & 1);
                float x = key < frames ? expf(fminf(p[h][v] * scale, 80.0f)) : 0.0f;
                p[h][v] = x, s[v >> 1] += x;
            }
        uint4 a = tile_of(p);
#pragma unroll
        for (int d = 0; d < D; d++) {
            tile_product(&o[2 * d], a, w[d]);
            if (j + 1 < j1) w[d] = V[(d * mt + j + 1) * 32];
        }
    }
    if (KS > 1) {
        if (part) {
#pragma unroll
            for (int d = 0; d < 2 * D; d++)
                others[part - 1][row][d][t] = make_float4(o[d][0], o[d][1], o[d][2], o[d][3]);
            for (int h = 0; h < 2; h++) sizes[part - 1][row][h][t] = s[h];
        }
        __syncthreads();
        if (part) return;
        for (int i = 0; i < KS - 1; i++) {
#pragma unroll
            for (int d = 0; d < 2 * D; d++) {
                float4 x = others[i][row][d][t];
                o[d][0] += x.x, o[d][1] += x.y, o[d][2] += x.z, o[d][3] += x.w;
            }
            for (int h = 0; h < 2; h++) s[h] += sizes[i][row][h][t];
        }
    }
    for (int h = 0; h < 2; h++) s[h] = row_sum(s[h]), s[h] = s[h] > 0 ? 1.0f / s[h] : 0.0f;
#pragma unroll
    for (int d = 0; d < D; d++) {
#pragma unroll
        for (int h = 0; h < 2; h++)
            for (int v = 0; v < 4; v++) o[2 * d + h][v] *= s[v >> 1];
        out[((m * 48 + head * 6) + d) * 32 + t] = tile_of(&o[2 * d]);
    }
}
KERNEL encoder_attention_long(const uint4 *QK, const uint4 *V, uint4 *out, int mt, const Counts *n) {
    long_attention<2, 3>(QK, V, out, mt, n);
}

// ---- The encoder's other jobs

// One word (columns 2q, 2q + 1 of a half) of a row, or zero outside of 0 to `rows`.
FN u32 look(const u32 *x, int row, int rows, int kt, int k, int half, int q) {
    if (row < 0 || row >= rows) return 0;
    return x[word_at((row >> 4) * kt + k, row & 15, half, q)];
}

// Each channel's own 9-frame filter, batch norm (`after`: factor, then shift) and silu. All reads
// are on their way before the first one is needed.
KERNEL conv_time(const u32 *x, const float *weight, const float *bias, const float *after,
                 uint4 *out, const Counts *n, int kt) {
    int t = threadIdx.x, g = t >> 2, q = t & 3, m = blockIdx.x / kt, k = blockIdx.x % kt;
    int frames = n->heard, first = m * 16 + g - 4; // 17 rows from here on: 9 for each of two
    u32 in[2][17];
    float2 w[2][9], shift[2], norm[2][2];
#pragma unroll
    for (int h = 0; h < 2; h++) {
        int ch = k * 16 + h * 8 + 2 * q;
#pragma unroll
        for (int i = 0; i < 17; i++) {
            int row = min(max(first + i, 0), frames - 1);
            in[h][i] = x[word_at((row >> 4) * kt + k, row & 15, h, q)];
        }
        const float2 *from = (const float2 *)(weight + ch * 9);
#pragma unroll
        for (int d = 0; d < 9; d++) w[h][d] = from[d];
        shift[h] = *(const float2 *)(bias + ch);
        norm[h][0] = *(const float2 *)(after + ch * 2), norm[h][1] = *(const float2 *)(after + ch * 2 + 2);
    }
    float c[2][4];
#pragma unroll
    for (int h = 0; h < 2; h++) {
        // Nine numbers for the first channel, then for the second
        auto one = [&](int d) { return d & 1 ? w[h][d >> 1].y : w[h][d >> 1].x; };
#pragma unroll
        for (int r = 0; r < 2; r++) {
            float a = shift[h].x, b = shift[h].y;
#pragma unroll
            for (int d = 0; d < 9; d++) {
                int i = 8 * r + d;
                u32 v = first + i >= 0 && first + i < frames ? in[h][i] : 0;
                a += low(v) * one(d), b += high(v) * one(9 + d);
            }
            a = rounded(rounded(a) * norm[h][0].x + norm[h][0].y);
            b = rounded(rounded(b) * norm[h][1].x + norm[h][1].y);
            c[h][2 * r] = silu(a), c[h][2 * r + 1] = silu(b);
        }
    }
    out[(m * kt + k) * 32 + t] = tile_of(c);
}

// The first filters over the sound features, 1 to 256 channels, every second frame and row.
// A row of the result is a frame and a feature: 4 tiles of rows per frame.
KERNEL conv_first(const float *x, const float *stats, const float *weight, const float *bias,
                  uint4 *out, const Counts *n) {
    int t = threadIdx.x, g = t >> 2, q = t & 3, tile = blockIdx.x >> 2;
    int time = tile >> 2, part = tile & 3, frames = n->sound;
    float in[2][9], mean[2][3], size[2][3];
#pragma unroll
    for (int r = 0; r < 2; r++) {
        int f0 = 2 * (part * 16 + g + 8 * r) - 1;
#pragma unroll
        for (int i = 0; i < 3; i++) {
            int f = min(max(f0 + i, 0), 127);
            mean[r][i] = stats[f], size[r][i] = stats[128 + f];
        }
#pragma unroll
        for (int i = 0; i < 9; i++)
            in[r][i] = x[min(max(2 * time + i / 3 - 1, 0), frames - 1) * 128 + min(max(f0 + i % 3, 0), 127)];
    }
#pragma unroll
    for (int r = 0; r < 2; r++)
#pragma unroll
        for (int i = 0; i < 9; i++) {
            int a = 2 * time + i / 3 - 1, f = 2 * (part * 16 + g + 8 * r) + i % 3 - 1;
            bool there = a >= 0 && a < frames && f >= 0 && f < 128;
            in[r][i] = there ? rounded((in[r][i] - mean[r][i % 3]) / size[r][i % 3]) : 0.0f;
        }
    for (int k = (blockIdx.x & 3) * 4, last = k + 4; k < last; k++) {
        float c[2][4];
        for (int h = 0; h < 2; h++)
            for (int v = 0; v < 4; v++) {
                int ch = k * 16 + h * 8 + 2 * q + (v & 1);
                float s = bias[ch];
#pragma unroll
                for (int i = 0; i < 9; i++) s += in[v >> 1][i] * weight[ch * 9 + i];
                c[h][v] = silu(rounded(s));
            }
        out[(tile * 16 + k) * 32 + t] = tile_of(c);
    }
}

// Each channel's own 3 x 3 filter, every second frame and row. `wide`: tiles of rows per
// frame of the input; the result has half as many rows, at least one tile.
KERNEL conv_apart(const u32 *x, const float *weight, const float *bias, uint4 *out,
                  const Counts *n, int wide) {
    int t = threadIdx.x, g = t >> 2, q = t & 3, half_wide = wide / 2, k = blockIdx.x & 15;
    int tile = blockIdx.x >> 4, time = tile / half_wide, part = tile % half_wide;
    int frames = wide == 4 ? n->half : n->quarter;
    // All reads first, and those outside from the nearest place inside
    u32 in[2][2][9];
    float2 w[2][9], shift[2];
#pragma unroll
    for (int h = 0; h < 2; h++) {
        int ch = k * 16 + h * 8 + 2 * q;
#pragma unroll
        for (int r = 0; r < 2; r++)
#pragma unroll
            for (int i = 0; i < 9; i++) {
                int at = min(max(2 * time + i / 3 - 1, 0), frames - 1);
                int f = min(max(2 * (part * 16 + g + 8 * r) + i % 3 - 1, 0), wide * 16 - 1);
                in[h][r][i] = x[word_at((at * wide + (f >> 4)) * 16 + k, f & 15, h, q)];
            }
#pragma unroll
        for (int i = 0; i < 9; i++) w[h][i] = ((const float2 *)(weight + ch * 9))[i];
        shift[h] = *(const float2 *)(bias + ch);
    }
    float c[2][4];
#pragma unroll
    for (int h = 0; h < 2; h++) {
        auto one = [&](int d) { return d & 1 ? w[h][d >> 1].y : w[h][d >> 1].x; };
#pragma unroll
        for (int r = 0; r < 2; r++) {
            float a = shift[h].x, b = shift[h].y;
#pragma unroll
            for (int i = 0; i < 9; i++) {
                int at = 2 * time + i / 3 - 1, f = 2 * (part * 16 + g + 8 * r) + i % 3 - 1;
                u32 v = at < 0 || at >= frames || f < 0 || f >= wide * 16 ? 0 : in[h][r][i];
                a += low(v) * one(i), b += high(v) * one(9 + i);
            }
            c[h][2 * r] = a, c[h][2 * r + 1] = b;
        }
    }
    out[(tile * 16 + k) * 32 + t] = tile_of(c);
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
    int want; // the piece that the draft has next, or -1
};
#define VOCABULARY 16384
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
// The sound of a phrase as the program left it: whole numbers of 16 bits if it has no others.
struct Sound {
    Counts counts;
    int samples, whole;
};
// Brings the sound to the card and makes it ready: noise so small that nobody hears it, then what
// is left of each sample without most of the one before. Every sum is rounded as on a processor.
KERNEL fetch_sound(const Sound *about, const float *shared, const float *noise, float *wave,
                   Counts *counts) {
    const int MARGIN = 200; // half a window
    int t = threadIdx.x, first = blockIdx.x * 1024 - MARGIN; // 4 samples for each of 256 threads
    int samples = about->samples, whole = about->whole;
    if (blockIdx.x == 0 && t == 0) *counts = about->counts;
    int at = first + t * 4; // of 4 samples side by side, and so are the reads
    // The sample before them comes from the thread before, because the way to the shared memory is long
    const bool any = at >= 0 && at < samples, alone = !(t & 31) && at > 0 && at <= samples;
    float x[5];
    if (whole) {
        const short *from = (const short *)shared;
        short4 v = any ? *(const short4 *)(from + at) : make_short4(0, 0, 0, 0);
        x[0] = alone ? from[at - 1] / 32768.0f : 0.0f;
        x[1] = v.x / 32768.0f, x[2] = v.y / 32768.0f, x[3] = v.z / 32768.0f, x[4] = v.w / 32768.0f;
    } else {
        float4 v = any ? *(const float4 *)(shared + at) : make_float4(0, 0, 0, 0);
        x[0] = alone ? shared[at - 1] : 0.0f;
        x[1] = v.x, x[2] = v.y, x[3] = v.z, x[4] = v.w;
    }
    float before = __shfl_up_sync(0xffffffffu, x[4], 1);
    if (t & 31) x[0] = before;
#pragma unroll
    for (int i = 0; i < 5; i++) {
        int j = at + i - 1;
        bool there = j >= 0 && j < samples;
        float n = there ? noise[j] : 0.0f;
        x[i] = there ? isfinite(x[i]) ? __fadd_rn(x[i], n) : n : 0.0f;
    }
    float4 y;
    auto less = [&](int i) { return at + i < samples ? __fsub_rn(x[i + 1], __fmul_rn(0.97f, x[i])) : 0.0f; };
    y.x = less(0), y.y = less(1), y.z = less(2), y.w = less(3);
    ((float4 *)wave)[blockIdx.x * 256 + t] = y;
}

// Between two steps, while the processor thinks: weights that the next one starts with.
KERNEL bring(const u32 *next, int lines) { ask_next(next, lines); }

// The weights' rows for the word pieces. After the first step (`shift` 0), they are what the
// steps before have put into `ids`, by text and place.
KERNEL embed(const u32 *ids, const u32 *table, uint4 *x, const Rows *rows, int shift, int kt,
             const u32 *next, int lines) {
    ask_next(next, lines);
    int m = blockIdx.x, t = threadIdx.x, g = (t & 31) >> 2, q = t & 3;
    for (int k = t >> 5; k < kt; k += 4) { // 4 warps
        u32 w[4] = {0, 0, 0, 0};
        for (int i = 0; i < 2; i++) {
            Row r = rows[m].row[g + 8 * i];
            if (r.text < 0) continue;
            u32 id = shift ? ids[r.text * ROOM * 16 + r.at + shift] : r.id;
            int n = id >> 4, row = id & 15;
            uint4 v = whole(take(table, n, k, kt, (row & 7) * 4 + q),
                            least(table, VOCABULARY / 16, kt, n));
            for (int h = 0; h < 2; h++) w[i + 2 * h] = word(v, (row >> 3) + 2 * h);
        }
        x[(m * kt + k) * 32 + (t & 31)] = make_uint4(w[0], w[1], w[2], w[3]);
    }
}

// The norm and turn of one head of 8 tiles as it came from its product. The products have narrower
// blocks than a head, so they leave this to the kernel after them.
FN void finish_head(uint4 *head, const float *weight, float eps, const float *turns, int pos0,
                    int pos1) {
    float c[16][4];
#pragma unroll
    for (int j = 0; j < 8; j++) {
        uint4 x = head[j];
        c[2 * j][0] = low(x.x), c[2 * j][1] = high(x.x);
        c[2 * j][2] = low(x.y), c[2 * j][3] = high(x.y);
        c[2 * j + 1][0] = low(x.z), c[2 * j + 1][1] = high(x.z);
        c[2 * j + 1][2] = low(x.w), c[2 * j + 1][3] = high(x.w);
    }
    head_norm<8>(c, weight, eps, turns, pos0, pos1);
#pragma unroll
    for (int j = 0; j < 8; j++) head[j] = tile_of(&c[2 * j]);
}

// Finishes the keys of head n for 16 rows and puts them to their positions.
FN void put_keys(const uint4 *raw, int m, int n, const float *weight, const float *turns, u32 *K,
                 const Rows *rows, int shift, float eps) {
    int t = threadIdx.x & 31, g = t >> 2, q = t & 3;
    uint4 k[8];
#pragma unroll
    for (int j = 0; j < 8; j++) k[j] = raw[(m * 32 + n * 8 + j) * 32 + t];
    int text[2], pos[2];
#pragma unroll
    for (int h = 0; h < 2; h++) {
        Row r = rows[m].row[g + 8 * h];
        text[h] = r.text, pos[h] = r.at + shift;
    }
    finish_head(k, weight, eps, turns, pos[0], pos[1]);
#pragma unroll
    for (int h = 0; h < 2; h++) {
        if (text[h] < 0) continue;
#pragma unroll
        for (int j = 0; j < 8; j++) {
            int tile = (text[h] * ROOM + (pos[h] >> 4)) * 32 + n * 8 + j;
            K[word_at(tile, pos[h] & 15, 0, q)] = h ? k[j].y : k[j].x;
            K[word_at(tile, pos[h] & 15, 1, q)] = h ? k[j].w : k[j].z;
        }
    }
}

// Questions, keys and values of the look at the text so far: 64 + 32 + 32 tiles per 16 rows. Values go
// to their positions in the memory of their text, and questions still need `finish_head`. The blocks that
// make one head of keys count themselves in `done`, and the last of them finishes it from `raw`.
template <int F, int P, int MB, int NB, int D, int KS>
FN void text_heads(const uint4 *x, const u32 *B, const float *weight, const float *turns, uint4 *Q,
                   uint4 *raw, u32 *done, u32 *K, u16 *V, const Rows *rows, int shift, int mt,
                   float eps, const u32 *next, int lines) {
    __shared__ Team<MB, NB, D, 1, KS> team;
    Spot at(MB, NB, D, 1, mt);
    float c[MB][2 * NB][4];
    bool mine = tall<F, P, MB, NB, KS>(team, c, x, B, at, mt, 128, 64, eps);
    ask_next(next, lines);
    if (!mine) return;
    int t = threadIdx.x & 31, g = t >> 2, q = t & 3;
    for (int i = 0; i < MB && at.m + i < mt; i++) {
        int m = at.m + i;
        if (at.n < 96) {
            uint4 *to = at.n < 64 ? Q + (m * 64 + at.n) * 32 : raw + (m * 32 + at.n - 64) * 32;
            for (int j = 0; j < NB; j++) to[j * 32 + t] = tile_of(&c[i][2 * j]);
            if (at.n < 64) continue;
            int n = (at.n - 64) / 8;
            __threadfence(); // what this block wrote is there before it counts
            __syncwarp();
            u32 before = t ? 0 : atomicAdd(&done[m * 4 + n], 1);
            if (__shfl_sync(0xffffffffu, before, 0) != 8 / NB - 1) continue;
            __threadfence();
            if (t == 0) done[m * 4 + n] = 0;
            put_keys(raw, m, n, weight + 128, turns, K, rows, shift, eps);
            continue;
        }
#pragma unroll
        for (int h = 0; h < 2; h++) {
            Row r = rows[m].row[g + 8 * h];
            int pos = r.at + shift;
            if (r.text < 0) continue;
#pragma unroll
            for (int j = 0; j < 2 * NB; j++) {
                int tile = (r.text * 32 + at.n - 96 + (j >> 1)) * ROOM + (pos >> 4);
#pragma unroll
                for (int e = 0; e < 2; e++) {
                    int w = word_at(tile, (j & 1) * 8 + 2 * q + e, pos >> 3 & 1, pos >> 1 & 3);
                    V[w * 2 + (pos & 1)] = round16(c[i][j][2 * h + e]);
                }
            }
        }
    }
}

KERNEL text_attention(const uint4 *Q, const uint4 *K, const uint4 *V, uint4 *out,
                      const Rows *rows, int shift, int mt, const float *weight,
                      const float *turns, float eps, const u32 *next, int lines) {
    ask_next(next, lines);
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
    int pair = h / 2 * 8, pos0 = r->row[g].at + shift, pos1 = r->row[g + 8].at + shift;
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
                 [=](uint4 *ask) { finish_head(ask, weight, eps, turns, pos0, pos1); },
                 [=](int d, int j) { return (j / ROOM * 32 + pair + d) * ROOM + j % ROOM; }, find,
                 [=](int i, int key) { return key < trunk[i] || key >= first[i] && key <= last[i]; });
}

// They still need `finish_head`.
template <int F, int P, int MB, int NB, int D, int KS>
FN void sound_questions(const uint4 *x, const u32 *B, uint4 *Q, int mt, float eps, const u32 *next,
                        int lines) {
    __shared__ Team<MB, NB, D, 1, KS> team;
    Spot at(MB, NB, D, 1, mt);
    float c[MB][2 * NB][4];
    bool mine = tall<F, P, MB, NB, KS>(team, c, x, B, at, mt, 64, 64, eps);
    ask_next(next, lines);
    if (!mine) return;
    for (int i = 0; i < MB && at.m + i < mt; i++)
        for (int j = 0; j < NB; j++)
            Q[((at.m + i) * 64 + at.n + j) * 32 + (threadIdx.x & 31)] = tile_of(&c[i][2 * j]);
}

// Keys and values of all layers lie side by side: 256 tiles; `layer` picks its 64.
KERNEL sound_attention(const uint4 *Q, const uint4 *K, const uint4 *V, uint4 *out,
                       const Rows *rows, int layer, int mt, int ft, const float *weight, float eps,
                       const u32 *next, int lines) {
    ask_next(next, lines);
    __shared__ Sums<8> sums;
    int m = blockIdx.x % mt, h = blockIdx.x / mt, d = layer * 64 + h * 8;
    int g = (threadIdx.x & 31) >> 2, first = rows[m].from, last = min(rows[m].to, ft);
    Row r[2] = {rows[m].row[g], rows[m].row[g + 8]};
    attention<8>(sums, Q + (m * 64 + h * 8) * 32, K + d * 32, 256, V + d * ft * 32,
                 out + (m * 64 + h * 8) * 32,
                 [=](uint4 *ask) { finish_head(ask, weight, eps, nullptr, 0, 0); },
                 [=](int d, int j) { return d * ft + j; },
                 [=](int n) { return first + n < last ? first + n : -1; },
                 [=](int i, int key) { return key >= r[i].from && key < r[i].to; });
}

template <int F, int P, int MB, int NB, int D, int KS>
FN void few_add(const uint4 *A, const u32 *B, uint4 *x, int mt, int kt, const u32 *next, int lines) {
    __shared__ Team<MB, NB, D, 1, KS> team;
    Spot at(MB, NB, D, 1, mt);
    float c[MB][2 * NB][4];
    bool mine = tall<F, P, MB, NB, KS>(team, c, A, B, at, mt, 64, kt);
    ask_next(next, lines);
    if (!mine) return;
    for (int i = 0; i < MB && at.m + i < mt; i++)
        for (int j = 0; j < NB; j++)
            add_tile(&c[i][2 * j], &x[((at.m + i) * 64 + at.n + j) * 32 + (threadIdx.x & 31)], 1);
}

template <int F, int P, int MB, int NB, int D, int KS>
FN void few_up(const uint4 *x, const u32 *B, uint4 *out, int mt, float eps, const u32 *next,
               int lines) {
    __shared__ Team<MB, NB, D, 1, KS> team;
    Spot at(MB, NB, D, 1, mt);
    float c[MB][2 * NB][4];
    bool mine = tall<F, P, MB, NB, KS>(team, c, x, B, at, mt, 384, 64, eps);
    ask_next(next, lines);
    if (!mine) return;
    for (int i = 0; i < MB && at.m + i < mt; i++)
        for (int j = 0; j < NB; j += 2)
            out[((at.m + i) * 192 + (at.n + j) / 2) * 32 + (threadIdx.x & 31)] =
                gated_tile<true>(&c[i][2 * j]);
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
#define MIDDLE 16.0f // about where the scores of likely pieces lie, so that exp keeps its range
// The piece that ends a text, and the one that the model writes if nothing is said.
enum { END = 3, EMPTY = 13764 };

// From the scores of 16 * NB pieces for 16 rows, tile row m and pieces from tile n on: the sums for
// the log probabilities, the scores that are asked for, and the best piece so far.
template <int NB>
FN void score_pieces(const float (&c)[2 * NB][4], int m, int n, u64 *best, float *sums,
                     float *ends, const Rows *rows, int mt, u64 *tops = nullptr) {
    int g = (threadIdx.x & 31) >> 2, q = threadIdx.x & 3;
    // For the log probability: the sum of exp of all scores, and the largest one, not rounded
    float all[2] = {0, 0}, top[2] = {0, 0};
    for (int j = 0; j < 2 * NB; j++)
        for (int v = 0; v < 4; v++) {
            all[v >> 1] += expf(c[j][v] - MIDDLE);
            top[v >> 1] = fmaxf(top[v >> 1], c[j][v]);
        }
    for (int h = 0; h < 2; h++) {
        int row = (m * 16 + g + 8 * h) * 2;
        float s = row_sum(all[h]), x = top[h];
        x = fmaxf(x, __shfl_xor_sync(0xffffffffu, x, 1));
        x = fmaxf(x, __shfl_xor_sync(0xffffffffu, x, 2));
        if (q == 0) atomicAdd(&sums[row], s), atomicMax((u32 *)sums + row + 1, __float_as_uint(x));
        // `rows` is null for the guess layer, whose rows are frames of sound
        const int watched[3] = {END, EMPTY, rows ? rows[m].row[g + 8 * h].want : -1};
        for (int k = 0; k < 3; k++) {
            if (watched[k] < 0) continue;
            int j = watched[k] / 8 - 2 * n, col = watched[k] % 8;
            // Asked one by one, because a number for a place would put all of c in slow memory
#pragma unroll
            for (int i = 0; i < 2 * NB; i++)
                if (i == j && q == col / 2)
                    ends[(m * 16 + g + 8 * h) * 3 + k] = col & 1 ? c[i][2 * h + 1] : c[i][2 * h];
        }
    }
    u64 r[2] = {0, 0};
    for (int j = 0; j < 2 * NB; j++)
        for (int v = 0; v < 4; v++)
            r[v >> 1] = max(r[v >> 1], rank(rounded(c[j][v]), n * 16 + j * 8 + 2 * q + (v & 1)));
    for (int h = 0; h < 2; h++) {
        u64 y = best_of_row(r[h]);
        if (q == 0) atomicMax(&best[m * 16 + g + 8 * h], y);
        if (q == 0 && tops) tops[(m * 16 + g + 8 * h) * 256 + n / NB] = y;
    }
}

template <int F, int P, int MB, int NB, int D, int KS>
FN void next_piece(const uint4 *x, const u32 *B, const float *weight, u64 *best, float *sums, float *ends,
                   const Rows *rows, int mt, float eps) {
    __shared__ Team<MB, NB, D, 1, KS> team;
    Spot at(MB, NB, D, 1, mt);
    float c[MB][2 * NB][4];
    bool mine = tall<F, P, MB, NB, KS>(team, c, x, B, at, mt, VOCABULARY / 16, 64, eps, weight);
    if (!mine) return;
    for (int i = 0; i < MB && at.m + i < mt; i++)
        score_pieces<NB>(c[i], at.m + i, at.n, best, sums, ends, rows, mt);
}

// Every shape of the decoder's products: tiles across, and the five digits from above.
#define OF(M, N, K) K / 10000 * 8 - 8, K % 10, M, N, K / 1000 % 10, K / 10 % 10
// The first list has those that `few_up` cannot have, because it makes pairs of tiles.
#define PEN_ONE(X) X(1, 1, 11182)
#define PEN_ANY(X) X(1, 2, 11182) X(2, 2, 11182) X(2, 2, 11144) X(1, 4, 11142) X(1, 4, 11182)
#define ONE_KERNELS(M, N, K)                                                                     \
    KERNEL text_heads_##M##_##N##_##K(const uint4 *x, const u32 *B, const float *w,              \
                                      const float *r, uint4 *Q, uint4 *raw, u32 *done, u32 *k,   \
                                      u16 *v, const Rows *rows, int shift, int mt, float e,      \
                                      const u32 *next, int lines) {                              \
        text_heads<OF(M, N, K)>(x, B, w, r, Q, raw, done, k, v, rows, shift, mt, e, next,        \
                                lines);                                                          \
    }                                                                                            \
    KERNEL sound_questions_##M##_##N##_##K(const uint4 *x, const u32 *B, uint4 *Q, int mt,       \
                                           float e, const u32 *next, int lines) {                \
        sound_questions<OF(M, N, K)>(x, B, Q, mt, e, next, lines);                               \
    }                                                                                            \
    KERNEL few_add_##M##_##N##_##K(const uint4 *A, const u32 *B, uint4 *x, int mt, int kt,       \
                                   const u32 *next, int lines) {                                 \
        few_add<OF(M, N, K)>(A, B, x, mt, kt, next, lines);                                      \
    }                                                                                            \
    KERNEL next_piece_##M##_##N##_##K(const uint4 *x, const u32 *B, const float *w, u64 *best,   \
                                      float *sums, float *ends, const Rows *rows, int mt,        \
                                      float e) {                                                 \
        next_piece<OF(M, N, K)>(x, B, w, best, sums, ends, rows, mt, e);                         \
    }
#define ANY_KERNELS(M, N, K)                                                                     \
    ONE_KERNELS(M, N, K)                                                                         \
    KERNEL few_up_##M##_##N##_##K(const uint4 *x, const u32 *B, uint4 *o, int mt, float e,       \
                                  const u32 *next, int lines) {                                  \
        few_up<OF(M, N, K)>(x, B, o, mt, e, next, lines);                                        \
    }
PEN_ONE(ONE_KERNELS)
PEN_ANY(ANY_KERNELS)

template <int F, int P, int NB, int W>
FN void tall_pieces(const uint4 *x, const u32 *B, u64 *best, float *sums, float *ends, int mt,
                    u64 *tops) {
    __shared__ Team<1, NB, 0, W, 1> team;
    Spot at(1, NB, 0, W, mt);
    float c[1][2 * NB][4];
    tall<F, P, 1, NB, 1>(team, c, x, B, at, mt, 1024, 64);
    score_pieces<NB>(c[0], at.m, at.n, best, sums, ends, nullptr, mt, tops);
}
KERNEL guess_piece_1_4_10111(const uint4 *x, const u32 *B, u64 *best, float *sums, float *ends, int mt,
                             u64 *tops) {
    tall_pieces<0, 1, 4, 1>(x, B, best, sums, ends, mt, tops);
}
KERNEL guess_piece_1_4_20111(const uint4 *x, const u32 *B, u64 *best, float *sums, float *ends, int mt,
                             u64 *tops) {
    tall_pieces<8, 1, 4, 1>(x, B, best, sums, ends, mt, tops);
}
// Writes the next pieces to `out`, step by step, and to their places in `ids`.
// `odds`: the log probability of the piece, `none`: those of END, EMPTY and the draft's piece.
KERNEL next_pick(u64 *best, u32 *ids, u32 *out, const Rows *rows, int shift, int mt, float *sums,
                 const float *ends, float *odds, float *none) {
    Row r = rows[blockIdx.x].row[threadIdx.x];
    int i = blockIdx.x * 16 + threadIdx.x, to = r.at + shift + 1;
    u32 id = ~(u32)best[i];
    float all = MIDDLE + logf(sums[i * 2]);
    odds[shift * mt * 16 + i] = sums[i * 2 + 1] - all;
    for (int k = 0; k < 3; k++)
        none[(shift * mt * 16 + i) * 3 + k] = k == 2 && r.want < 0 ? -1e9f : ends[i * 3 + k] - all;
    best[i] = 0, sums[i * 2] = sums[i * 2 + 1] = 0;
    out[shift * mt * 16 + i] = id;
    if (r.text >= 0 && to < ROOM * 16) ids[r.text * ROOM * 16 + to] = id;
}

// The guess layer's last step: the likeliest piece of every encoder frame, which is already in
// `best`, or NOTHING if the row for "no new piece here" (`blank`, with the norm's weight in it)
// scores higher. One warp per 16 frames.
KERNEL guess_pick(const uint4 *x, const float *blank, u64 *best, u32 *out, int kt, float eps,
                  float *sums, float *levels) {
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
        levels[i] = nothing;
        best[i] = 0, sums[i * 2] = sums[i * 2 + 1] = 0;
    }
}

// The likeliest pieces of every encoder frame with their scores, of the best one in each 64: one
// warp per frame.
KERNEL guess_tops(const u64 *tops, u64 *out) {
    enum { MOST = 8 };
    int row = blockIdx.x * 4 + (threadIdx.x >> 5), t = threadIdx.x & 31;
    u64 x[8];
    for (int i = 0; i < 8; i++) x[i] = tops[row * 256 + i * 32 + t];
    for (int k = 0; k < MOST; k++) {
        u64 y = 0;
        for (int i = 0; i < 8; i++) y = max(y, x[i]);
        for (int d = 1; d < 32; d *= 2) {
            u64 z = (u64)__shfl_xor_sync(0xffffffffu, (u32)(y >> 32), d) << 32 |
                    __shfl_xor_sync(0xffffffffu, (u32)y, d);
            y = max(y, z);
        }
        for (int i = 0; i < 8; i++)
            if (x[i] == y) x[i] = 0;
        if (t == 0) out[row * MOST + k] = y;
    }
}

// Log probability of the piece after each row: first the largest value and the sum of 64
// pieces relative to it, then all of them together.
KERNEL chances(const uint4 *x, const u32 *B, const float *weight, const u32 *wanted_ids,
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
