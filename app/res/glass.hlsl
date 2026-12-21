// El cristal del notch (estilos Esmerilado y Líquido, D113).
//
// Un triángulo cubre el lienzo del notch. Cada píxel calcula a qué distancia
// está dentro del contorno del notch (el de gfx::notch_segments: arriba
// plano contra el borde de la pantalla, hombros cóncavos, esquinas de abajo
// redondeadas) y entonces:
//   borde   dobla la copia de la pantalla hacia dentro como una lente
//           convexa: el filo aumenta lo que tiene debajo (core::glass::rim_offset)
//   centro  enseña la copia esmerilada (dos desenfoques, mezclados por grosor)
//   tinte   oscurece hacia negro solo lo que pide el texto blanco, o aclara
//           hacia blanco lo que pide el texto oscuro del cristal claro (D133;
//           los dos elegidos en la CPU y mezclados por `lite.x`)
//   luz     corre por el filo, más brillante donde el borde mira a la luz
//   sombra  cae bajo el notch, más honda sobre fondos movidos
// El esmerilado es lo mismo sin lupa, sin dispersión y sin la parte nítida
// junto al borde. Sin copia de la pantalla el cuerpo es el fondo ahumado,
// translúcido, con la misma luz y sombra (la app normalmente dibuja entonces
// el estilo Ahumado sin pasar por aquí). La salida es BGRA premultiplicado.
// Sobre lo claro el cristal se vuelve blanquecino y la app pinta encima con
// la tinta oscura.

Texture2D sharpTex : register(t0);
Texture2D frostLo : register(t1);
Texture2D frostHi : register(t2);
SamplerState samp : register(s0);

cbuffer Glass : register(b0)
{
    float4 body;      // izquierda, arriba, derecha, abajo (px)
    float4 shape;     // radio de las esquinas, hombro, px por DIP, 1 = muestrear la copia
    float4 lens;      // bisel (px), lupa (px), potencia del borde, mezcla del esmerilado (0 fino .. 1 grueso)
    float4 tint;      // rgb: fondo ahumado; a: tinte hacia negro
    float4 light;     // xy: dirección de la luz; z: brillo del filo; w: resplandor
    float4 shadow;    // alfa, alcance (px), caída (px), opacidad del ahumado
    float4 copy;      // ancho y alto de la copia (px), saturación, dispersión
    float4 probe;     // x del primer píxel de la sonda, 1 = dibujar la sonda, fuerza de la lupa, nitidez junto al borde
    float4 origin;    // xy: dónde cae la esquina de la copia, en píxeles de esta ventana
    float4 lite;      // x: mezcla hacia el claro (0..1), y: tinte hacia blanco
};

struct VsOut
{
    float4 pos : SV_Position;
};

VsOut vs_main(uint id : SV_VertexID)
{
    VsOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return o;
}

// Distancia (px) de p al borde del notch, positiva dentro. Arriba está el
// borde de la pantalla, no cristal, así que no tiene filo.
float inside(float2 p)
{
    float x0 = body.x, y0 = body.y, x1 = body.z, y1 = body.w;
    float r = shape.x, s = shape.y;
    if (p.y > y1 - r && p.x < x0 + r)
        return r - length(p - float2(x0 + r, y1 - r));
    if (p.y > y1 - r && p.x > x1 - r)
        return r - length(p - float2(x1 - r, y1 - r));
    float d = y1 - p.y;
    // Junto al cuerpo cerca de arriba, el borde es el arco cóncavo del
    // hombro; más allá de su punta no hay notch.
    float dl = p.x - x0;
    float dr = x1 - p.x;
    if (p.y < y0 + s)
    {
        dl = p.x <= x0 - s ? -length(p - float2(x0 - s, y0)) : length(p - float2(x0 - s, y0 + s)) - s;
        dr = p.x >= x1 + s ? -length(p - float2(x1 + s, y0)) : length(p - float2(x1 + s, y0 + s)) - s;
    }
    return min(d, min(dl, dr));
}

// La sonda: cuatro píxeles de la fila de arriba, todos del color del cristal
// del primero, movidos estos pasos (1/255 cada uno). Demasiado poco para
// verse; tan exactos que si aparecen en la copia de la pantalla es que
// Windows metió el notch en su propia copia (glass.rs `probe_in`).
float3 probeStep(int k)
{
    if (k == 1) return float3(2.0, -1.0, 1.0);
    if (k == 2) return float3(-1.0, 2.0, -1.0);
    if (k == 3) return float3(1.0, 1.0, -2.0);
    return float3(0.0, 0.0, 0.0);
}

float4 ps_main(VsOut i) : SV_Target
{
    float2 p = i.pos.xy;
    int k = -1;
    if (probe.y > 0.5 && p.y < 1.0 && p.x >= probe.x && p.x < probe.x + 4.0)
    {
        k = (int)(p.x - probe.x);
        p.x = probe.x + 0.5;
    }
    float d = inside(p);
    float cov = saturate(d + 0.5);

    // Sombra: el contorno un poco más abajo, apagándose en `alcance`.
    float ds = inside(p - float2(0.0, shadow.z));
    float fall = 1.0 - saturate(-ds / max(shadow.y, 1.0));
    float sh = shadow.x * (ds >= 0.0 ? 1.0 : fall * fall);
    if (cov <= 0.0)
        return float4(0.0, 0.0, 0.0, sh);

    float2 g = float2(inside(p + float2(1.0, 0.0)) - inside(p - float2(1.0, 0.0)), inside(p + float2(0.0, 1.0)) - inside(p - float2(0.0, 1.0)));
    float gl = length(g);
    float2 nin = gl > 1e-4 ? g / gl : float2(0.0, -1.0);
    float x = saturate(d / max(lens.x, 1.0));
    float m = lens.y * pow(1.0 - x, lens.z) * probe.z;
    float w = pow(1.0 - x, 1.3) * probe.w;

    float3 col;
    float bodyA = 1.0;
    if (shape.w > 0.5)
    {
        float2 inv = 1.0 / copy.xy;
        float2 o = nin * m;
        float2 q = p - origin.xy;
        float disp = copy.w;
        float3 sharp = float3(
            sharpTex.Sample(samp, (q + o * (1.0 - disp)) * inv).r,
            sharpTex.Sample(samp, (q + o) * inv).g,
            sharpTex.Sample(samp, (q + o * (1.0 + disp)) * inv).b);
        float2 uv = (q + o) * inv;
        float3 frost = lerp(frostLo.Sample(samp, uv).rgb, frostHi.Sample(samp, uv).rgb, lens.w);
        float3 mat = lerp(frost, sharp, w);
        float l = dot(mat, float3(0.2126, 0.7152, 0.0722));
        mat = saturate(l + (mat - l) * copy.z);
        mat = saturate(mat * (1.0 + 0.10 * w));
        float3 dark = mat * (1.0 - tint.a);
        float3 pale = lerp(mat, float3(0.985, 0.985, 0.985), lite.y);
        col = lerp(dark, pale, lite.x);
    }
    else
    {
        // Algo más claro hacia arriba, como la luz sobre el cristal.
        col = tint.rgb;
        float sheen = saturate(1.0 - (p.y - body.y) / max(body.w - body.y, 1.0));
        col = lerp(col, float3(1.0, 1.0, 1.0), 0.07 * sheen);
        bodyA = shadow.w;
    }

    // Luz por el filo (el lado iluminado y el reflejo de dentro enfrente) y un
    // resplandor suave justo dentro del borde.
    float2 nout = -nin;
    float dl = dot(nout, light.xy);
    float facing = pow(max(dl, 0.0), 2.0) + 0.85 * pow(max(-dl, 0.0), 2.0);
    float px = shape.z;
    float rim = saturate(1.0 - (d - 1.0) / (1.7 * px)) * (0.30 + 0.70 * facing) * light.z;
    float glow = exp(-max(d - 1.0, 0.0) / (lerp(4.0, 7.0, lens.w) * px)) * light.w;
    float la = saturate(rim + glow);

    if (k >= 0)
    {
        // Primero a pasos enteros de 8 bits, para que cada empujón caiga exacto.
        col = col * (1.0 - la) + la;
        col = (round(saturate(col) * 255.0) + probeStep(k)) / 255.0;
        return float4(col, 1.0);
    }
    // El cuerpo (translúcido si es ahumado) y la luz encima.
    float a = (bodyA * (1.0 - la) + la) * cov;
    float3 pm = (col * bodyA * (1.0 - la) + la) * cov;
    return float4(pm, a + sh * (1.0 - a));
}
