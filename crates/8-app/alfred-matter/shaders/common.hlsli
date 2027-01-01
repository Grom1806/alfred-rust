// Общее для всех шейдеров: данные кадра и точка в полёте.
// Порядок полей Frame повторяет структуру Frame в src/stage/frame.rs, менять только вместе.

cbuffer Frame : register(b0)
{
    float4 clock;     // время, шаг, новые цели (1 на лету, 2 с чистого места), число точек
    float4 pour;      // перетекание: начало, разброс, полёт одной точки, вихрь
    float4 bend[2];   // изгибы потока: место и толщина
    float4 hub[2];    // середины прежней и новой фигуры: место и сжатие
    float4 hand;      // указатель: место, сила, радиус
    float4 burst;     // всплеск от нажатия: место, сила, радиус
    float4 light;     // направление света и размер зерна в полёте
    float4 ink;       // тёмная точка
    float4 paper;     // светлая точка
    float4 melt;      // x: уходящий лист не успел сомкнуться, y: картина проясняется на месте,
                      // z: след указателя, w: лист стоит
    float4 camera[2]; // середина, глубина, масштаб
    float4 wave[2];   // середина и размер волны
    float4 window[2]; // окно для обхвата
    float4 rope[2];   // обхват: толщина, бег, хватка, скругление
    float4 trail[32]; // чем прежнее окно обхвата отличалось от нынешнего: сейчас, 1/60 секунды назад,
                      // 2/60 и так далее; сдвиг угла и насколько было шире и выше, в долях
    float4 view;      // ширина и высота экрана в его точках, масштаб
    float4 shade;     // тень: цвет и сила
    float4 moved;     // сцена перешла на другой экран: сдвиг и масштаб прежних мест
};

// Точка на экране: её место, размер, цвета и пружина. 80 байт.
struct Grain
{
    float3 off;       // насколько отстала от своего пути
    float body;       // радиус пятнышка поверхности
    float3 vel;       // скорость отставания
    float mark;       // радиус тёмной точки на нём
    float3 at;        // место на экране, z на зрителя
    uint tilt;        // куда смотрит поверхность
    float3 caught;    // где её застала новая просьба: насколько далеко от своего места
    uint bodyInk;
    float3 pace;      // настоящая скорость на экране
    uint markInk;
};

static const float TAU = 6.2831853;

// Глубина экрана: ближе к зрителю меньше.
float depth_of(float z)
{
    return clamp(.5 - z / 3200., .005, .995);
}

uint pack_ink(float3 c)
{
    uint3 v = uint3(saturate(c) * 255. + .5);
    return v.x | v.y << 8 | v.z << 16;
}

float3 unpack_ink(uint v)
{
    return float3(v & 255, v >> 8 & 255, v >> 16 & 255) / 255.;
}

uint pack_tilt(float2 n)
{
    uint2 v = uint2(saturate(n * .5 + .5) * 65535. + .5);
    return v.x | v.y << 16;
}

float2 unpack_tilt(uint v)
{
    return float2(v & 65535, v >> 16) / 65535. * 2. - 1.;
}

// Расстояние до края прямоугольника со скруглением `r`: внутри меньше нуля.
float rounded(float2 p, float2 half_, float r)
{
    float2 q = abs(p) - half_ + r;
    return length(max(q, 0.)) + min(max(q.x, q.y), 0.) - r;
}

float3 random(float2 cell)
{
    float3 p = frac(cell.xyx * float3(.1031, .1030, .0973));
    p += dot(p, p.yxz + 33.33);
    return frac((p.xxy + p.yzz) * p.zyx);
}

// Доля пути до середины ближайшей капли; капли разной величины и стоят не по сетке.
float drop(float2 at, float size)
{
    float2 cell = floor(at / size);
    float best = 9.;
    [unroll]
    for (int i = 0; i < 9; i++)
    {
        float2 near = cell + float2(i % 3, i / 3) - 1.;
        float3 r = random(near + size);
        best = min(best, length(at / size - near - r.xy) * (.75 + .5 * r.z));
    }
    return best * .86;
}
