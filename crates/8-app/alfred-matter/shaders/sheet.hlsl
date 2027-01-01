// Чистый лист: капли растут, сливаются и закрываются в сплошную поверхность. Буквы лежат на нём
// готовой картинкой и берутся точка в точку, без сглаживания: поэтому они чёткие.
#include "common.hlsli"

cbuffer Sheet : register(b1)
{
    float4 box;       // место в единицах Windows
    float4 times;     // начало, разброс, полёт, рост капли
    float4 color;     // цвет листа и сила тени
    float4 shape;     // скругление; 1 сходится, -1 расходится; 1 ждут только буквы; полный рост
    float4 rim;       // цвет кромки у капель; какая часть первой кнопки уже открыта
    float4 keys[2];   // кнопки красного окна от его угла; ширина 0: кнопки нет
};

Texture2D<float4> letters : register(t0);
Texture2D<float> order : register(t1);
SamplerState smooth_ : register(s0);

static const float PAD = 60.;

struct Paper
{
    float4 pos : SV_Position;
    noperspective float2 at : AT;    // от левого верхнего угла листа
};

Paper sheet_vs(uint id : SV_VertexID)
{
    Paper o;
    float2 corner = float2(id & 1, id >> 1);
    o.at = lerp(-PAD, box.zw + PAD, corner);
    float2 spot = (box.xy + o.at) * view.z / view.xy;
    o.pos = float4(spot.x * 2. - 1., 1. - spot.y * 2., depth_of(-2.), 1.);
    return o;
}

bool inside(float2 at, float4 key)
{
    return all(at >= key.xy) && all(at < key.xy + key.zw);
}

float4 sheet_ps(Paper s) : SV_Target
{
    float2 middle = s.at - box.zw * .5;
    float edge = rounded(middle, box.zw * .5, shape.x);
    // Пока лист дорастает, очередь букв всё равно считается по полному.
    float when = times.x + order.SampleLevel(smooth_, s.at / float2(box.z, shape.w), 0.) * times.y;
    // Сколько прошло с прихода материи; при уходе время идёт назад.
    float t = shape.y > 0. ? clock.x - when - times.z : when + .05 - clock.x;
    float grown = t / times.w;

    float4 o = float4(color.rgb, 1.);
    float ink = 1., cover = 1.;
    [branch]
    if (grown < 1.6)
    {
        if (shape.z < .5)
        {
            float big = drop(s.at, 20.4);
            cover = smoothstep(-.02, .05, grown - big);
            float edge_ = (1. - smoothstep(0., .16, grown - big)) * cover
                * (1. - smoothstep(.9, 1.25, grown));
            o.rgb = lerp(o.rgb, rim.rgb, edge_ * .72);
        }
        ink = smoothstep(0., .16, (t - .10) / times.w - drop(s.at, 8.) * .95);
    }
    float4 text = letters.Load(int3(s.pos.xy - round(box.xy * view.z), 0)) * ink;
    o.rgb = o.rgb * (1. - text.a) + text.rgb;
    [unroll]
    for (int i = 0; i < 2; i++)
    {
        [branch]
        if (inside(s.at, keys[i]))
        {
            // Первая кнопка открывается слева направо: пока не открылась, она бледная.
            bool shut = i == 0 && s.at.x > keys[0].x + keys[0].z * rim.w;
            o.rgb = shut ? lerp(o.rgb, color.rgb, .62) : o.rgb;
            o.rgb += inside(hand.xy - box.xy, keys[i]) && !shut ? .06 * o.a : 0.;
        }
    }
    o *= cover * saturate(.5 - edge * view.z);

    float under = rounded(middle - float2(0., 16.), box.zw * .5, shape.x);
    float dark = color.a * smoothstep(0., 1., grown + shape.z) * (1. - smoothstep(-30., 46., under)) * .9;
    o.a += dark * (1. - o.a);
    if (o.a < .004)
        discard;
    return o;
}
