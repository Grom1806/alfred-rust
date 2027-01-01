// Надпись поверх точек: бумага, готовые буквы на ней и нить к тому, о чём она говорит.
#include "common.hlsli"

cbuffer Note : register(b1)
{
    float4 box;       // место бумаги в единицах Windows
    float4 tie;       // куда идёт нить, есть ли она и видимость всей надписи
    float4 plate;     // цвет бумаги и её плотность
    float4 calm;      // цвет ещё не прозвучавших слов и доля прозвучавших
    float4 shape;     // скругление, сила тени, поле до слов слева и справа, светлая кромка
    float4 alarm;     // красная строка: рост капель (0, если это не она), остаток срока, точек в
                      // ряду, во сколько раз она крупнее
};

Texture2D<float4> letters : register(t0);

static const float PAD = 26.;
static const float3 ACCENT = float3(.788, .227, .082);

struct Spot
{
    float4 pos : SV_Position;
    noperspective float2 at : AT;    // место на экране в единицах Windows
};

Spot note_vs(uint id : SV_VertexID)
{
    Spot o;
    float2 end = tie.z > 0. ? tie.xy : box.xy;
    float2 low = min(box.xy, end) - PAD;
    float2 high = max(box.xy + box.zw, end) + PAD;
    o.at = lerp(low, high, float2(id & 1, id >> 1));
    float2 spot = o.at * view.z / view.xy;
    o.pos = float4(spot.x * 2. - 1., 1. - spot.y * 2., 0., 1.);
    return o;
}

// Сколько точки экрана закрывает край на расстоянии `far` внутри или снаружи.
float covers(float far)
{
    return saturate(.5 - far * view.z);
}

float4 over(float4 top, float4 under)
{
    return top + under * (1. - top.a);
}

// Ряд точек под словами красной строки догорает справа налево вместе со сроком.
float4 fuse(float2 at)
{
    float2 step_ = float2((box.z - 2. * shape.z) / (alarm.z - 1.), 0.);
    float2 first = float2(box.x + shape.z, box.y + box.w - 13. * alarm.w);
    float i = clamp(round((at.x - first.x) / step_.x), 0., alarm.z - 1.);
    float left = saturate(alarm.y * alarm.z - i);
    float far = length(at - first - step_ * i);
    float dim = covers(far - 1.5 * alarm.w) * .30;
    return max(float4(1., 1., 1., 1.) * dim, covers(far - 2.3 * alarm.w * left) * step(.01, left));
}

float4 note_ps(Spot s) : SV_Target
{
    float4 o = 0.;
    [branch]
    if (tie.z > 0.)
    {
        // Нить от ближнего края бумаги. Стол под ней любой, поэтому у неё светлая кромка.
        float2 from = clamp(tie.xy, box.xy, box.xy + box.zw);
        float2 way = tie.xy - from;
        float along = saturate(dot(s.at - from, way) / max(dot(way, way), .01));
        float thread = length(s.at - from - way * along);
        float bead = length(s.at - tie.xy);
        float rim = max(covers(thread - 1.9) * .75, covers(bead - 4.9) * .95);
        o = float4(paper.rgb, 1.) * rim;
        o = over(float4(ink.rgb, 1.) * covers(thread - .75), o);
        o = over(float4(ACCENT, 1.) * covers(bead - 3.4), o);
    }
    float2 middle = s.at - box.xy - box.zw * .5;
    float edge = rounded(middle, box.zw * .5, shape.x);
    float under = rounded(middle - float2(0., 4.), box.zw * .5, shape.x);
    float dark = shape.y * (1. - smoothstep(-10., 20., under)) * saturate(edge + 1.);
    float body = covers(edge) * plate.a, inked = 1.;
    [branch]
    if (alarm.x > 0.)
    {
        // Красная строка смыкается из капель, а слова проступают на сомкнувшейся.
        body *= smoothstep(-.02, .05, alarm.x - drop(s.at - box.xy, 17. * alarm.w));
        inked = saturate((alarm.x - .85) * 4.);
        dark *= saturate(alarm.x);
    }
    o = over(float4(shade.rgb * dark, dark), o);
    float bright = covers(edge - shape.w) * step(.01, shape.w) * .92;
    o = over(float4(paper.rgb * bright, bright), o);
    o = over(float4(plate.rgb * body, body), o);
    float4 text = letters.Load(int3(s.pos.xy - round(box.xy * view.z), 0)) * inked;
    // Слова светлеют вслед за голосом.
    float at = (s.at.x - box.x - shape.z) / max(box.z - 2. * shape.z, 1.);
    float said = smoothstep(-.03, .03, calm.w * 1.06 - .03 - at);
    text.rgb = lerp(calm.rgb * text.a, text.rgb, said);
    o = over(text, o);
    if (alarm.z > 1.)
        o = over(fuse(s.at) * inked, o);
    o *= tie.w;
    if (o.a < .004)
        discard;
    return o;
}
