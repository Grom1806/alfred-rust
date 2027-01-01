// Мягкая тень материи: размыть в четверть экрана и положить под всё остальное.
#include "common.hlsli"

Texture2D<float> cast : register(t0);
SamplerState smooth_ : register(s0);

struct Screen
{
    float4 pos : SV_Position;
    float2 at : AT;
};

// Один треугольник больше экрана: диагонали, по которой делится прямоугольник, здесь нет.
Screen screen_vs(uint id : SV_VertexID)
{
    Screen o;
    o.at = float2(id << 1 & 2, id & 2);
    o.pos = float4(o.at.x * 2. - 1., 1. - o.at.y * 2., 0., 1.);
    return o;
}

float blur(float2 at, float2 way)
{
    float sum = 0., all = 0.;
    [unroll]
    for (int i = -7; i <= 7; i++)
    {
        float k = exp(-float(i * i) / 18.);
        sum += cast.SampleLevel(smooth_, at + way * i, 0.) * k;
        all += k;
    }
    return sum / all;
}

// Четверть единицы Windows на точку, а не четверть точки экрана: на плотном экране тень та же.
float2 texel()
{
    return 4. * view.z / view.xy;
}

float blur_x_ps(Screen s) : SV_Target
{
    return blur(s.at, float2(texel().x, 0.));
}

float blur_y_ps(Screen s) : SV_Target
{
    return blur(s.at, float2(0., texel().y));
}

float4 cover_ps(Screen s) : SV_Target
{
    // Свет слева сверху, поэтому тень сдвинута вправо и вниз.
    float2 shift = float2(-6., -14.) * view.z / view.xy;
    float a = smoothstep(0., 1., cast.SampleLevel(smooth_, s.at + shift, 0.)) * shade.a;
    return float4(shade.rgb * a, a);
}
