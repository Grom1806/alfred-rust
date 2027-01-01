// Один шаг всех точек: где каждая должна быть, как её сносит и как она выглядит.
#include "common.hlsli"

struct Dot
{
    float3 pos;
    float order;      // когда трогается, от 0 до 1
    uint normal;      // направление и открытость свету, по байту со знаком
    uint ink;         // цвет и шаг между точками
    uint kind;        // часть, род, шаг рисунка, признаки
};

StructuredBuffer<Dot> leaving : register(t0);
StructuredBuffer<Dot> coming : register(t1);
// По три строки на часть, сначала прежняя фигура; дальше насколько какая часть приглушена, по
// четыре в строке.
StructuredBuffer<float4> places : register(t2);
StructuredBuffer<float> loud : register(t3);
RWStructuredBuffer<Grain> grains : register(u0);

static const uint PARTS = 72;
static const uint WAVE = 1, ROPE = 2;
static const uint TWO = 1, PLAIN = 2, LETTER = 4, MELT = 8, MUTE = 16, GLASS = 32, SOFT = 64;
static const float WIDEST = 16.;

float hash(float p)
{
    p = frac(p * .1031);
    p *= p + 33.33;
    p *= p + p;
    return frac(p);
}

float4 signed_bytes(uint v)
{
    int4 s = int4(v << 24, v << 16, v << 8, v) >> 24;
    return clamp(float4(s) / 127., -1., 1.);
}

float heard(float ago)
{
    float x = saturate(ago) * 127.;
    uint i = min(uint(x), 126u);
    return lerp(loud[i], loud[i + 1], x - float(i));
}

// Толщина волны: от середины к краям уходит то, что уже прозвучало.
float thickness(float u, float high)
{
    float a = abs(u), room = pow(max(0., 1. - a * a), .62);
    float ripple = sin(u * 9. - clock.x * 1.3) * .5 + sin(u * 17. + clock.x * .9) * .28;
    float calm = (3.2 + 1.6 * ripple * room + 4.5 * room) * min(1., high / 70.);
    return calm + high * room * heard(a * .98 + .004);
}

struct Spot
{
    float3 at;
    float3 normal;    // куда смотрит поверхность: по нему ложится свет
    float3 face;      // то же от глаза, а не от экрана: по нему видно, повёрнута ли она к нам
    float shown;
};

// На край широкой картины глаз смотрит сбоку, до трети прямого угла. По одному экрану
// внутренняя сторона крайнего кресла считалась бы отвёрнутой, и сквозь него зияла бы пустота.
float3 from_eye(float3 normal, float3 ray)
{
    float3 axis = float3(ray.y, -ray.x, 0.), side = cross(axis, normal);
    return normal + side + cross(axis, side) / (1. + ray.z);
}

Spot on_part(uint side, Dot dot_, float3 n)
{
    uint row = (side * PARTS + (dot_.kind & 255)) * 3;
    float4 a = places[row], b = places[row + 1], c = places[row + 2], p = float4(dot_.pos, 1.);
    Spot o;
    o.at = float3(dot(a, p), dot(b, p), dot(c, p));
    o.normal = normalize(float3(dot(a.xyz, n), dot(b.xyz, n), dot(c.xyz, n)) + 1e-6);
    float4 cam = camera[side];
    o.face = from_eye(o.normal, normalize(cam.xyz - o.at));
    o.at.xy = cam.xy + (o.at.xy - cam.xy) * (cam.z / (cam.z - o.at.z));
    // Уменьшенная часть уменьшает и точки, иначе они слились бы в пятно; увеличенная не редеет:
    // точки растут вместе с ней.
    float3 sides = float3(length(float3(a.x, b.x, c.x)), length(float3(a.y, b.y, c.y)),
        length(float3(a.z, b.z, c.z)));
    float longest = max(sides.x, max(sides.y, sides.z)) / cam.w;
    float volume = abs(dot(a.xyz, cross(b.xyz, c.xyz)));
    o.shown = longest < 1. ? longest : clamp(pow(volume, 1. / 3.) / cam.w, 1., 2.);
    return o;
}

// Насколько часть приглушена: пока речь об одной, остальные отступают.
float dimmed(uint side, uint kind)
{
    uint part = kind & 255, row = 2 * 3 * PARTS + side * PARTS / 4 + part / 4;
    return (kind >> 8 & 255) == 0 ? places[row][part % 4] : 0.;
}

Spot on_wave(uint side, float3 p)
{
    float4 w = wave[side];
    float high = w.w * .5, r = thickness(p.x, high), step = .004;
    float slope = (thickness(p.x + step, high) - r) / (step * w.z * .5);
    float s, c;
    sincos(p.y, s, c);
    Spot o;
    o.shown = clamp(sqrt(r / (high * .34)), .34, 1.7);
    o.at = float3(w.x + p.x * w.z * .5, w.y - r * c, r * s);
    o.face = o.normal = normalize(float3(-slope, -c, s));
    return o;
}

// Чем окно отличалось от нынешнего `ago` секунд назад: сдвиг угла и насколько было шире и выше.
float4 trailed(float ago)
{
    float step = min(ago * 60., 30.99);
    uint i = uint(step);
    return lerp(trail[i], trail[i + 1], step - float(i));
}

Spot on_rope(uint side, float3 p)
{
    float4 box = window[side], k = rope[side];
    float W = box.z, H = box.w, whole = 2. * (W + H), s = frac(p.x + k.y) * whole;
    float2 at, along;
    if (s < W) { at = float2(s, 0.); along = float2(1., 0.); }
    else if (s < W + H) { at = float2(W, s - W); along = float2(0., 1.); }
    else if (s < 2. * W + H) { at = float2(2. * W + H - s, H); along = float2(-1., 0.); }
    else { at = float2(0., whole - s); along = float2(0., -1.); }
    float2 o = float2(along.y, -along.x);
    // Углы скруглены, как у самих окон.
    float2 half_ = float2(W, H) * .5, m = at - half_, z = max(abs(m) - (half_ - k.w), 0.);
    if (z.x > 0. && z.y > 0.)
    {
        float2 g = normalize(z);
        m = sign(m) * ((half_ - k.w) + g * k.w);
        o = sign(m) * g;
        at = m + half_;
    }
    float t = clock.x, a = s / whole * TAU, sn, cs;
    float ripple = sin(a * 5. - t * 2.6) * .5 + sin(a * 9. + t * 1.7 + 1.) * .3
        + sin(a * 2. + t * .8) * .4;
    float thick = k.x * (1. + .42 * ripple * k.z);
    sincos(p.y, sn, cs);
    float off = cs * thick;
    // Языки, которыми материя держит окно за край.
    if (cs < 0.)
        off *= 1. + 2.2 * max(0., sin(a * 11. + t * .7) * sin(a * 3. - t * .5)) * k.z;
    Spot r;
    r.at = float3(box.xy + at + o * (off + thick * .35), sn * thick + 6.);
    r.face = r.normal = normalize(float3(o * cs, sn));
    r.shown = sn < -.05 && off < -1. ? 0. : 1.;
    // Немногие точки отстают от окна и догоняют его той же дорогой. Ровный хвост был бы второй
    // рамкой, поэтому чем дальше точка от края окна, тем сильнее её сносит пылью внутрь дороги.
    float lag = hash(p.x * 917.3 + p.y * 31.7);
    float ago = pow(lag, 12.) * .50 + pow(lag, 3.) * .005;
    float4 was = trailed(ago);
    // Точка с правого края прежнего окна догоняет правый край: оно могло быть и другого размера.
    float2 late = was.xy + (m + half_) * was.zw;
    float2 dust = float2(hash(lag * 61.7 + 3.), hash(lag * 23.9 + 7.));
    float stray = saturate(ago * 4.) * saturate(abs(rounded(m + late, half_, k.w)) / 200.);
    // По ширине не дальше, чем по высоте: пыль с боков широкого окна закрыла бы его середину. А у
    // окна, которое разворачивается, пыль ещё внутри прежнего, малого.
    float2 small = min(1. + was.zw, 1.);
    float2 inward = clamp(-m * small, -half_.y * small.y, half_.y * small.y);
    r.at.xy += late + stray * (inward * dust * .9 + (dust - .5) * 52.);
    return r;
}

Spot stand(uint side, Dot dot_, float3 n)
{
    uint kind = dot_.kind >> 8 & 255;
    Spot o;
    [branch]
    if (kind == WAVE)
        o = on_wave(side, dot_.pos);
    else if (kind == ROPE)
        o = on_rope(side, dot_.pos);
    else
        o = on_part(side, dot_, n);
    return o;
}

float3 swirl(float3 p, float t)
{
    return float3(
        sin(p.y * .021 + t * 1.9) + .6 * sin(p.x * .033 - t * 1.3 + p.z * .02),
        sin(p.x * .019 - t * 1.6) + .6 * sin(p.y * .037 + t * 1.1),
        sin((p.x + p.y) * .017 + t * 1.4));
}

struct Look
{
    float body, mark;
    float3 bodyInk, markInk, face;
};

// Как на гравюре: цвет поверхности ровный, а свет и тень набраны размером точек на ней.
Look look(float size, Spot spot, float open, float quiet, float h, Dot dot_)
{
    uint kind = dot_.kind >> 8 & 255, flags = dot_.kind >> 24;
    float gap = float(dot_.ink >> 24) / 255. * WIDEST * size;
    float mark = float(dot_.kind >> 16 & 255) / 255. * WIDEST * size;
    Look o;
    // У тонкого листа видны обе стороны.
    float back = (flags & TWO) && spot.face.z < 0. ? -1. : 1.;
    o.face = spot.face * back;
    o.bodyInk = unpack_ink(dot_.ink);
    float lit = .34 * (.35 + .65 * open)
        + .80 * saturate(dot(spot.normal * back, light.xyz) * .80 + .20) * lerp(.55, 1., open)
        - pow(1. - saturate(o.face.z), 3.) * .22;
    lit = clamp(lit, 0., 1.15);
    if (kind == WAVE || kind == ROPE)
        lit = lerp(lit, .92, .34);
    float bright = dot(o.bodyInk, float3(.3, .59, .11));
    float faces = smoothstep(-.12, .02, o.face.z);
    float cover;
    if (bright > .40)
    {
        float dark = saturate(1.02 - lit);
        cover = smoothstep(.10, 1.05, dark) * .98 * (bright < .72 ? .92 : 1.);
        if (flags & SOFT)
            cover = smoothstep(.38, 1.12, dark) * .44;
        o.markInk = ink.rgb;
        o.bodyInk *= lerp(.90, 1.03, saturate(lit));
    }
    else
    {
        cover = smoothstep(.40, 1.16, lit) * .50 * (flags & SOFT ? .62 : 1.);
        o.markInk = flags & SOFT ? lerp(o.bodyInk, paper.rgb, .42) : paper.rgb;
        o.bodyInk *= lerp(.75, 1.25, saturate(lit));
    }
    if (flags & PLAIN)
        cover = 0.;
    if (flags & GLASS)
    {
        // Поверхности у стекла нет: светлые и редкие тёмные точки, гуще к краю.
        cover = smoothstep(.34, .94, 1. - abs(o.face.z)) * .78 + .11;
        o.markInk = h > .66 ? ink.rgb : lerp(paper.rgb, ink.rgb, .45);
    }
    o.body = faces > .001 && !(flags & GLASS) ? gap * 1.56 : 0.;
    o.mark = mark * sqrt(cover / 3.1416) * 1.16 * faces;
    if (o.mark < .18)
        o.mark = 0.;
    if (flags & LETTER)
    {
        o.body = 0.;
        o.mark = mark * .62;
        o.markInk = unpack_ink(dot_.ink);
    }
    if (flags & MUTE)
        o.body = o.mark = 0.;
    o.bodyInk = lerp(o.bodyInk, paper.rgb * .94, .62 * quiet);
    o.mark *= 1. - .6 * quiet;
    return o;
}

[numthreads(256, 1, 1)]
void main(uint3 thread : SV_DispatchThreadID)
{
    uint slot = thread.x;
    if (slot >= uint(clock.w))
        return;
    float t = clock.x, dt = clock.y, id = float(slot);
    float h = hash(id * 1.37 + .7), h2 = hash(id * 2.11 + 3.1), h3 = hash(id * .73 + 9.4);

    Dot was = leaving[slot], is = coming[slot];
    // Картина проясняется на месте: спрятанная точка растёт сразу там, где ей стоять, лишняя тает,
    // а зерном в полёте не становится никто, иначе по стоящей картине бежала бы рябь.
    bool still = melt.y > .5, born = still && (was.kind >> 24 & (MUTE | MELT));
    if (born)
        was = is;
    float4 wasFace = signed_bytes(was.normal), isFace = signed_bytes(is.normal);
    Spot from = stand(0, was, wasFace.xyz), to = stand(1, is, isFace.xyz);
    if (still && (is.kind >> 24 & MUTE))
        to = from;

    // Доля пути. Когда перетекания нет, начало далеко в прошлом и все на месте.
    float s = saturate((t - pour.x - is.order * pour.y - (h - .5) * .10)
        / (pour.z * (.82 + .36 * h2)));
    float e = s < .5 ? 2. * s * s : 1. - pow(abs(2. - 2. * s), 2.4) / 2.;

    // Сойтись к изгибу, пролететь жгутом, раскрыться на месте.
    float3 loose = float3(h, h2, h3) * 2. - 1.;
    loose /= max(length(loose), .3);
    float3 c1 = bend[0].xyz + (from.at - hub[0].xyz) * hub[0].w + loose * bend[0].w;
    float3 c2 = bend[1].xyz + (to.at - hub[1].xyz) * hub[1].w + loose * bend[1].w;
    float3 q0 = lerp(from.at, c1, e), q1 = lerp(c1, c2, e), q2 = lerp(c2, to.at, e);
    float3 path = lerp(lerp(q0, q1, e), lerp(q1, q2, e), e);
    float air = sin(3.14159 * s);
    path += air * swirl(path + loose * 30., t) * pour.w * (.4 + .6 * h3);

    // Пружина: точка догоняет свой путь, а не стоит на нём гвоздём.
    Grain grain = grains[slot];
    grain.at = grain.at * moved.z + float3(moved.xy, 0.);
    grain.off *= moved.z;
    grain.vel *= moved.z;
    grain.caught *= moved.z;
    grain.pace *= moved.z;
    float3 off = grain.off, vel = grain.vel, caught = grain.caught;
    // Кто остался стоять (очередь давно прошла), тот перемены не замечает.
    if (clock.z > 1.5 || (clock.z > .5 && is.order > -100.))
    {
        // Новую просьбу точка встречает там, где её застали, и с тем же ходом: оттуда она и
        // свернёт, когда подойдёт её очередь. На чистом экране все начинают со своих мест.
        bool clean = clock.z > 1.5;
        caught = clean || born ? 0. : grain.at - path;
        vel = clean || born ? 0. : clamp(grain.pace, -1400., 1400.);
        off = 0.;
    }
    float3 lag = caught * (1. - e) * (1. - e);
    path += lag;
    float stiff = 170. * lerp(1., .45, air);
    float3 force = -stiff * off - 2. * sqrt(stiff) * .52 * vel;
    float2 away = path.xy + off.xy - hand.xy;
    float far = length(away) + .001, push = hand.z * exp(-far * far / (hand.w * hand.w));
    force += float3(away / far * push, push * .55) * (.6 + .8 * h);
    vel += force * dt;
    if (burst.z > 0.)
    {
        float2 out_ = path.xy + off.xy - burst.xy;
        float l = length(out_) + .5, a = burst.z * exp(-l * l / (burst.w * burst.w));
        vel += float3(out_ / l * a * (.35 + .9 * h), a * (.2 + h2 * .8));
        vel.y -= a * .35 * h3;
    }
    if ((is.kind >> 8 & 255) == WAVE)
    {
        // На резком звуке с волны срываются капли.
        float a = abs(is.pos.x), now = heard(a * .98), rise = max(0., now - heard(a * .98 + .03));
        if (hash(id * .013 + floor(t * 9.)) < rise * .34 * step(.12, now))
            vel += float3(0., -cos(is.pos.y) * (120. + 320. * h), sin(is.pos.y) * 160.);
    }
    off += vel * dt;
    float behind = length(off);
    if (behind > 900.)
        off *= 900. / behind;
    behind = length(off + lag);

    // Вид: у прежней фигуры, в полёте зерном, у новой фигуры.
    Look a = look(camera[0].w, from, wasFace.w, dimmed(0, was.kind), h, was);
    Look b = look(camera[1].w, to, isFace.w, dimmed(1, is.kind), h, is);
    a.body *= from.shown;
    a.mark *= from.shown;
    b.body *= to.shown;
    b.mark *= to.shown;
    if (born)
        a.body = a.mark = 0.;
    float gone = 1. - smoothstep(0., .09, s), here = smoothstep(.86, 1., s);
    if (still)
    {
        here = smoothstep(0., 1., s);
        gone = 1. - here;
    }
    float astray = smoothstep(5., 60., behind);
    float3 at = path + off;
    if (is.kind >> 24 & MELT)
    {
        // Точки листа растворяются в нём, а под указателем проступают снова.
        float whole = smoothstep(0., .32, t - pour.x - is.order * pour.y - pour.z - .16);
        float2 near = at.xy - hand.xy;
        float wake = saturate(melt.z * exp(-dot(near, near) / (hand.w * hand.w * .7))
            + smoothstep(2.5, 14., behind));
        whole = max(whole, melt.w);
        b.body *= 1. - whole;
        b.mark = lerp(b.mark, lerp(0., max(b.mark, .55), wake), whole);
    }
    if (was.kind >> 24 & MELT)
    {
        a.body *= smoothstep(0., .02, s);
        a.mark = lerp(.7, a.mark, .5) * smoothstep(0., .03, s);
        // Листа, в котором эти точки растворились бы, нет: они так и остались в полёте.
        gone *= 1. - melt.x;
    }
    gone *= 1. - astray;
    here *= 1. - astray;
    float flies = saturate(1. - gone - here), size = light.w * (.78 + .5 * h2);
    float body = a.body * gone + b.body * here + size * flies;
    float mark = a.mark * gone + b.mark * here + size * flies * lerp(.42, .92, step(.62, h3));
    float shown = min(1., lerp(from.shown, to.shown, step(.5, s)) * 4.);
    if (s > 0. && s < 1. && shown < .5)
        body = max(body, size);

    float3 flyInk = lerp(lerp(a.bodyInk, b.bodyInk, smoothstep(.3, .7, s)), paper.rgb, .55);
    grain.pace = clock.z > 1.5 ? 0. : (at - grain.at) / dt;
    grain.off = off;
    grain.vel = vel;
    grain.at = at;
    grain.caught = caught;
    grain.body = body;
    grain.mark = mark;
    grain.tilt = pack_tilt(normalize(a.face * gone + b.face * here
        + float3(0., 0., 1.) * flies + 1e-5).xy);
    grain.bodyInk = pack_ink(gone > .5 ? a.bodyInk : here > .5 ? b.bodyInk : flyInk);
    grain.markInk = pack_ink(gone > .5 ? a.markInk : here > .5 ? b.markInk : ink.rgb);
    grains[slot] = grain;
}
