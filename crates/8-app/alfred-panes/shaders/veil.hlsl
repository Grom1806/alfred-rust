// Полёт: точки в воздухе и лист, в который севшие точки срастаются.

struct Grain {
    float2 at;
    float r;    // меньше нуля: точка села в свою клетку
    uint ink;
};

StructuredBuffer<Grain> grains : register(t0);
Texture2D<float4> picture : register(t1);
StructuredBuffer<Grain> before : register(t2); // те же точки в прошлом кадре

cbuffer Veil : register(b0) {
    float2 size;   // слой, в точках экрана
    float2 corner; // левый верхний угол окна на нём
    float2 room;   // размер окна
    float2 cell;   // и одной клетки
    uint2 count;   // клеток поперёк и вниз
    float curve;   // скругление углов окна
    float scale;   // точек экрана в единице Windows
    float4 halo;   // тёмный ободок летящей точки: без него светлая пропала бы на белом
    float4 rim;    // край растущего листа
    float4 edging; // черта, которой Windows обводит окно; в плотности её толщина
    float shade;   // тень под листом
    float flow;    // во сколько раз кадр обычного экрана длиннее этого
};

float4 on_screen(float2 at) {
    float2 part = at / size;
    return float4(part.x * 2.0 - 1.0, 1.0 - part.y * 2.0, 0.0, 1.0);
}

float3 paint(uint ink) {
    return float3(ink & 255, (ink >> 8) & 255, (ink >> 16) & 255) / 255.0;
}

struct Dot {
    float4 place : SV_Position;
    noperspective float2 off : TEXCOORD0;    // от середины точки: вперёд по ходу и вбок
    nointerpolation float2 size : TEXCOORD1; // радиус и длина следа
    nointerpolation float3 ink : COLOR0;
};

Dot fly_vs(uint corner_ : SV_VertexID, uint n : SV_InstanceID) {
    Grain one = grains[n];
    Grain was = before[n];
    float2 way = was.r > 0.0 ? (one.at - was.at) * flow : 0.0;
    float far = length(way);
    float2 ahead = far > 0.01 ? way / far : float2(1.0, 0.0);
    Dot o;
    o.size = float2(one.r, min(far, 9.0 * one.r));
    // Единица сверху нужна для сглаживания.
    float2 part = float2(corner_ & 1, corner_ >> 1);
    float reach = one.r + halo.a * scale + 1.0;
    o.off = float2(lerp(-max(reach, o.size.y), reach, part.x), lerp(-reach, reach, part.y));
    float2 at = one.at + ahead * o.off.x + float2(-ahead.y, ahead.x) * o.off.y;
    // Севшая точка уходит за край вся целиком и ничего не стоит: её рисует лист.
    o.place = one.r > 0.0 ? on_screen(at) : float4(3.0, 3.0, 3.0, 1.0);
    o.ink = paint(one.ink);
    return o;
}

float4 fly_ps(Dot o) : SV_Target {
    float far = length(o.off) - o.size.x;
    // Точка мельче точки экрана не может быть и маленькой, и плотной: она становится бледнее.
    float thick = saturate(o.size.x / 0.6);
    float body = saturate(0.5 - far) * thick;
    float ring = saturate(0.5 - far + halo.a * scale) * 0.34 * (1.0 - body);
    // За быстрой точкой тянется тающий след: по нему видно, куда идёт стая.
    float gone = saturate(-o.off.x / max(o.size.y, 0.01));
    float trail = saturate(0.5 + o.size.x * (1.0 - gone) - abs(o.off.y)) * step(o.off.x, 0.0);
    trail *= 0.5 * (1.0 - gone) * thick * (1.0 - body) * (1.0 - ring);
    return float4(o.ink * (body + trail) + halo.rgb * ring, body + ring + trail);
}

struct Cloth {
    float4 place : SV_Position;
};

// Вокруг окна оставлено место для тени.
Cloth cloth_vs(uint corner_ : SV_VertexID) {
    float2 part = float2(corner_ & 1, corner_ >> 1);
    float pad = 44.0 * scale;
    Cloth o;
    o.place = on_screen(corner + lerp(-pad, room + pad, part));
    return o;
}

float rounded(float2 at, float2 half_) {
    float2 q = abs(at) - half_ + curve;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - curve;
}

float4 cloth_ps(Cloth o) : SV_Target {
    float2 at = o.place.xy - corner;
    float2 half_ = room * 0.5;
    float edge = rounded(at - half_, half_);
    float cover = saturate(0.5 - edge);
    [branch]
    if (cover <= 0.0) {
        float under = rounded(at - half_ - float2(0.0, 7.0) * scale, half_);
        float dark = shade * 0.20 * pow(saturate(1.0 - under / (34.0 * scale)), 2.4);
        return float4(float3(0.02, 0.07, 0.06) * dark, dark);
    }
    float3 real = picture.Load(int3(at, 0)).rgb;
    real = lerp(real, edging.rgb, saturate(edge + 0.5 + edging.a) * step(0.01, edging.a));

    int2 here = clamp(int2(at / cell), 0, int2(count) - 1);
    float whole = length(cell) * 0.5 + 0.5;
    [branch]
    if (-grains[here.y * count.x + here.x].r >= whole)
        return float4(real, 1.0) * cover;

    // Расстояние до листа складывается из ближних клеток так, что между точками вырастают перемычки,
    // как между каплями: касаясь, они уже одно целое.
    float side = max(cell.x, cell.y);
    float soft = 9.0 / side;
    float sum = 0.0, seen = 0.0;
    float3 ink = 0.0;
    [unroll]
    for (int n = 0; n < 9; n++) {
        int2 near = here + int2(n % 3, n / 3) - 1;
        if (any(near < 0) || any(near >= int2(count)))
            continue;
        Grain one = grains[near.y * count.x + near.x];
        if (one.r >= 0.0)
            continue;
        float w = exp(-(length(at - (near + 0.5) * cell) + one.r) * soft);
        sum += w;
        ink += paint(one.ink) * w;
        seen += smoothstep(0.38, 0.56, -one.r / side) * w;
    }
    if (sum <= 0.0)
        discard;
    float far = -log(sum) / soft;
    float body = saturate(0.5 - far) * cover;
    if (body <= 0.0)
        discard;
    seen /= sum;
    // Сросшиеся точки уже показывают настоящий кадр окна: буквы становятся чёткими на своём месте.
    float3 made = lerp(ink / sum, real, seen);
    made = lerp(made, rim.rgb, smoothstep(-1.8, -0.2, far) * (1.0 - seen) * 0.55);
    return float4(made * body, body);
}
