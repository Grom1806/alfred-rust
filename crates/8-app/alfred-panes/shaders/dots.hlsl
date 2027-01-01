// Точки окна: каждая один прямоугольник, край сглажен по расстоянию до него.

struct Dot {
    float2 at;
    float r;
    uint ink;
};

StructuredBuffer<Dot> dots : register(t0);

cbuffer Frame : register(b0) {
    float2 size;  // точек экрана в окне
    float scale;  // точек экрана в единице Windows
    uint shape;   // 0 круг, 1 квадрат, 2 ромб
};

struct Seen {
    float4 place : SV_Position;
    float2 off : TEXCOORD0;
    nointerpolation float r : TEXCOORD1;
    nointerpolation float4 ink : COLOR0;
};

Seen dot_vs(uint corner : SV_VertexID, uint n : SV_InstanceID) {
    Dot one = dots[n];
    float r = one.r * scale;
    // Ромб той же площади, что и круг, вытянут дальше; единица сверху нужна для сглаживания.
    float reach = r * (shape == 2 ? 1.2533 : 1.0) + 1.0;
    float2 off = (float2(corner & 1, corner >> 1) * 2.0 - 1.0) * reach;
    float2 at = (one.at * scale + off) / size;
    Seen seen;
    seen.place = float4(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0);
    seen.off = off;
    seen.r = r;
    seen.ink = float4(one.ink & 255, (one.ink >> 8) & 255, (one.ink >> 16) & 255, one.ink >> 24) / 255.0;
    return seen;
}

float4 dot_ps(Seen seen) : SV_Target {
    float2 a = abs(seen.off);
    float edge = length(seen.off) - seen.r;
    if (shape == 1) edge = max(a.x, a.y) - seen.r * 0.886;
    if (shape == 2) edge = (a.x + a.y - seen.r * 1.2533) * 0.7071;
    // Точка мельче точки экрана не может быть и маленькой, и плотной: она становится бледнее.
    float dense = saturate(0.5 - edge) * saturate(seen.r / 0.6) * seen.ink.a;
    return float4(seen.ink.rgb * dense, dense);
}
