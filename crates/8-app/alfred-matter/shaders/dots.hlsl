// Точки на экране. Каждая рисуется кружком, наклонённым вместе с поверхностью под ней: поэтому
// соседние кружки смыкаются в сплошную поверхность, а не лежат сеткой.
#include "common.hlsli"

StructuredBuffer<Grain> grains : register(t0);

struct Disc
{
    float4 pos : SV_Position;
    noperspective float2 at : AT;    // от середины, в точках экрана
    nointerpolation float2 tilt : TILT;
    nointerpolation float radius : RADIUS;
    nointerpolation float3 ink : INK;
};

Disc disc(uint id, float3 at, float radius, float pad, uint ink, uint tilt)
{
    Disc o;
    float2 corner = float2(id & 1, id >> 1 & 1) * 2. - 1.;
    o.radius = radius * view.z;
    o.at = corner * (o.radius + pad);
    float2 spot = (at.xy * view.z + o.at) / view.xy;
    // Невидимая точка уходит за край вся целиком и ничего не стоит.
    o.pos = radius < .05
        ? float4(3., 3., 3., 1.)
        : float4(spot.x * 2. - 1., 1. - spot.y * 2., depth_of(at.z), 1.);
    o.tilt = unpack_tilt(tilt);
    o.ink = unpack_ink(ink);
    return o;
}

// Насколько поверхность кружка в этом месте ближе к зрителю, чем его середина.
float lean(float2 tilt, float2 at)
{
    return -dot(tilt, at) / sqrt(max(.12, 1. - dot(tilt, tilt)));
}

Disc body_vs(uint id : SV_VertexID)
{
    Grain g = grains[id >> 2];
    return disc(id, g.at, g.body, 0., g.bodyInk, g.tilt);
}

struct Solid
{
    float4 ink : SV_Target;
    float depth : SV_Depth;
};

Solid body_ps(Disc d)
{
    float z = lean(d.tilt, d.at);
    if (dot(d.at, d.at) + z * z * .92 > d.radius * d.radius)
        discard;
    Solid o;
    o.ink = float4(d.ink, 1.);
    o.depth = saturate(d.pos.z - z / view.z / 3200.);
    return o;
}

// Второй проход сглаживает края тех же кружков.
Disc edge_vs(uint id : SV_VertexID)
{
    Grain g = grains[id >> 2];
    return disc(id, g.at + float3(0., 0., .4), g.body, 1., g.bodyInk, g.tilt);
}

// Тёмные точки лежат чуть выше поверхности.
Disc mark_vs(uint id : SV_VertexID)
{
    Grain g = grains[id >> 2];
    return disc(id, g.at + float3(0., 0., 2.2 + g.body * .9), g.mark, 1., g.markInk, g.tilt);
}

float4 smooth_ps(Disc d) : SV_Target
{
    float z = lean(d.tilt, d.at);
    float a = saturate(.5 + d.radius - sqrt(dot(d.at, d.at) + z * z * .92));
    if (a < .02)
        discard;
    return float4(d.ink, 1.) * a;
}

// Тень: те же точки, но в четверть экрана и крупнее.
Disc shadow_vs(uint id : SV_VertexID)
{
    Grain g = grains[id >> 2];
    float radius = g.body < .05 ? 0. : max(g.body * 1.5, 2.2);
    return disc(id, g.at, radius, 0., 0, 0x80008000);
}

float shadow_ps(Disc d) : SV_Target
{
    float r = dot(d.at, d.at) / (d.radius * d.radius);
    if (r > 1.)
        discard;
    return 1. - r * .4;
}
