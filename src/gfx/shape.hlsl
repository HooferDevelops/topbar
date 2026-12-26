// Every pill and panel is one signed-distance rounded rect. Shape 0 is the island;
// shapes with p.y > 0 melt into it when they get close.
struct Shape {
    float4 rect;   // x y w h (px)
    float4 p;      // radius, merge k, shadow strength, opacity
    float4 top;    // rgba
    float4 bot;    // rgba
    float4 glow;   // rgb + strength
    float4 glowp;  // centre x,y (0..1 of rect), radius (px), border alpha
    float4 sizes;  // shadow width, padded reach, half the short side (px), 0
};
cbuffer C : register(b0) {
    float4 view;   // w h count scale
    float4 bounds; // x0 y0 x1 y1 (px)
    float4 edge;   // start/end fade (px), vertical, 0
    float4 glass;  // amount, tint, surface origin on screen (px)
    float4 texel;  // screen texel, crop offset (px)
    float4 others; // bounds excluding the island (px)
    Shape s[40];
};
// The screen behind, sharp and in three blurred sizes.
Texture2D sharp : register(t0);
Texture2D fine : register(t1);
Texture2D soft : register(t2);
Texture2D haze : register(t3);
SamplerState smp : register(s0);

float4 vs(uint id : SV_VertexID) : SV_Position {
    float2 t = float2(id & 1, id >> 1);
    float2 px = lerp(bounds.xy, bounds.zw, t);
    return float4(px.x / view.x * 2 - 1, 1 - px.y / view.y * 2, 0, 1);
}

// Distance and outward direction.
float3 sd(float2 p, float4 r, float rad) {
    float2 h = r.zw * 0.5;
    float most = min(h.x, h.y);
    rad = min(rad, most);
    // Glass corners start turning earlier and more gently than a circle, except on pills.
    float wide = min(rad * lerp(1, 1.3, glass.x), most);
    float e = 2 + 0.6 * saturate((wide / max(rad, 1e-3) - 1) / 0.3);
    float2 c = p - r.xy - h;
    float2 side = c < 0 ? -1 : 1;
    float2 q = abs(c) - h + wide;
    if (q.x <= 0 || q.y <= 0) return float3(max(q.x, q.y) - wide, (q.x > q.y ? float2(1, 0) : float2(0, 1)) * side);
    float2 o = max(q, 1e-3);
    // A pill has circular ends. Its distance and normal need no powers.
    [branch] if (wide == rad) {
        float len = length(o);
        return float3(len - rad, (o / len) * side);
    }
    float m = max(o.x, o.y);
    float2 w = pow(o / m, e);
    float2 g = w / o;
    float l = m * pow(w.x + w.y, 1 / e);
    // The length of the slope turns this into pixels near the edge.
    float steep = l / m * length(g) * m / (w.x + w.y);
    return float3((l - wide) / max(steep, 0.5), normalize(g) * side);
}

float3 fill(float2 p, Shape a, out float alpha) {
    float t = saturate((p.y - a.rect.y) / max(a.rect.w, 1));
    float4 c = lerp(a.top, a.bot, smoothstep(0, 1, t));
    float2 g = a.rect.xy + a.glowp.xy * a.rect.zw;
    float f = saturate(1 - length((p - g) / max(a.glowp.z, 1)));
    c.rgb += a.glow.rgb * a.glow.a * f * f * (3 - 2 * f);
    alpha = lerp(c.a, 1, glass.x) * a.p.w;
    return c.rgb;
}

// The screen, with a blur of 0 (sharp) to 3.
float3 behind(float2 px, float blur) {
    float2 uv = px * texel.xy;
    float3 a = blur < 1 ? sharp.SampleLevel(smp, uv, 0).rgb : blur < 2 ? fine.SampleLevel(smp, uv, 0).rgb : soft.SampleLevel(smp, uv, 0).rgb;
    float3 b = blur < 1 ? fine.SampleLevel(smp, uv, 0).rgb : blur < 2 ? soft.SampleLevel(smp, uv, 0).rgb : haze.SampleLevel(smp, uv, 0).rgb;
    return lerp(a, b, saturate(blur - min(floor(blur), 2)));
}

// How far light that falls straight down lands from where it entered, `x` of the way (0..1) across a
// rounded rim that is `rim` wide, on glass that is `thick` deep.
float bend(float x, float rim, float thick) {
    float q = 1 - max(x, 0.004);
    float up = pow(max(1 - pow(q, 2.4), 1e-4), 1 / 2.4);
    float slope = pow(q / up, 1.4);
    float in_ = atan(slope);
    float out_ = asin(sin(in_) / 1.5);
    return tan(in_ - out_) * (thick + 0.5 * up * rim);
}

// What is behind a slab with a rounded rim, `d` px from its edge, `n` pointing out.
float3 refract_(float2 p, float d, float2 n, float half_, float3 colour) {
    float sc = view.w;
    // Panels are thicker than pills: they bend more and scatter more.
    float big = smoothstep(24 * sc, 110 * sc, half_);
    float rim = min(half_, lerp(15, 44, big) * sc);
    float x = saturate(-d / rim);
    float2 at = p + glass.zw;
    float blur = lerp(1.6, 3, big);
    blur = lerp(blur, lerp(0.8, 1.6, big), smoothstep(0, 1, 1 - x));
    float3 c;
    [branch] if (x >= 1) {
        c = behind(at, blur);
    } else {
        float off = bend(x, rim, lerp(20, 64, big) * sc);
        c.r = behind(at - n * off * 0.94, blur).r;
        c.g = behind(at - n * off, blur).g;
        c.b = behind(at - n * off * 1.06, blur).b;
    }
    float3 w = float3(0.2126, 0.7152, 0.0722);
    float light = dot(haze.SampleLevel(smp, at * texel.xy, 0).rgb, w);
    c = max(lerp(dot(c, w), c, 1.35), 0) * lerp(1.25, 1, saturate(light * 2));
    float3 own = c;
    // Text on top is white, so bright places get more of the dark tint.
    float tint = lerp(glass.y, 1, lerp(0.58, 0.70, big) * smoothstep(0.22, 0.85, light));
    c = lerp(c, lerp(dot(colour, w), colour, 0.35), saturate(tint));
    // Glass is never quite black.
    c = lerp(c, 1, 0.045);
    // A hairline of light from the top left, and where it leaves at the bottom right. It takes the
    // colour of what is behind.
    float f = dot(n, normalize(float2(-0.66, -0.75)));
    float lit = 0.10 + 0.58 * pow(saturate(f), 2.6) + 0.40 * pow(saturate(-f), 2.6);
    float line_ = saturate(1.3 - abs(d + 0.7 * sc) / (0.7 * sc));
    float3 shine = lerp(own / max(max(own.r, max(own.g, own.b)), 0.15), 1, 0.45);
    float inner = exp(d / (lerp(3, 7, big) * sc)) * 0.06 * (0.35 + 0.65 * abs(f));
    return lerp(c, shine, saturate(lit * line_ + inner));
}

float4 ps(float4 pos : SV_Position) : SV_Target {
    float2 p = pos.xy;
    int n = (int)view.z;
    // Beyond the pills only the island can contribute. Skip the empty corners.
    [branch] if (any(p < others.xy) || any(p > others.zw)) {
        float4 r = s[0].rect;
        if (any(p < r.xy - s[0].sizes.y) || any(p > r.xy + r.zw + s[0].sizes.y)) return 0;
        n = 1;
    }
    float shadow = 0;
    float3 d = float3(1e6, 0, 0);
    float3 col = 0;
    float alpha = 0;
    float border = 0;
    float half_ = 0;

    float a0;
    float3 c0 = 0;
    float3 d0 = d;
    float h0 = 0;
    if (n > 0) {
        d0 = sd(p, s[0].rect, s[0].p.x);
        c0 = fill(p, s[0], a0);
        h0 = s[0].sizes.z;
        d = d0; col = c0; alpha = a0; border = s[0].glowp.w; half_ = h0;
    }
    [loop] for (int i = 0; i < n; i++) {
        Shape a = s[i];
        // Outside the shadow and merge range this shape cannot affect the pixel.
        float2 outside = abs(p - a.rect.xy - a.rect.zw * 0.5) - a.rect.zw * 0.5;
        [branch] if (max(outside.x, outside.y) > a.sizes.y) continue;
        if (a.p.z > 0) {
            float2 q = p - float2(0, a.sizes.x * 0.23);
            float ds = max(sd(q, a.rect, a.p.x).x, 0) / a.sizes.x;
            shadow = max(shadow, a.p.z * a.p.w * exp(-ds * ds * 3.2));
        }
        if (i == 0 || a.p.w <= 0.001) continue;
        float ai;
        float3 di = sd(p, a.rect, a.p.x);
        float3 ci = fill(p, a, ai);
        float hi = a.sizes.z;
        float k = a.p.y;
        if (k > 0) {
            float h = saturate(0.5 + 0.5 * (d0.x - di.x) / k);
            float3 m = lerp(d0, di, h);
            m.x -= k * h * (1 - h);
            ci = lerp(c0, ci, h);
            ai = lerp(a0, ai, h);
            hi = lerp(h0, hi, h);
            di = m;
        }
        // Where shapes overlap the more solid one shows, so that one fading out cuts no hole.
        float was = saturate(0.5 - d.x) * alpha, now = saturate(0.5 - di.x) * ai;
        if (now > was + 0.001 || (now > was - 0.001 && di.x < d.x)) { d = di; col = ci; alpha = ai; border = a.glowp.w; half_ = hi; }
    }

    float cov = saturate(0.5 - d.x);
    float rim = saturate(1 - abs(d.x + 1.0)) * border;
    float3 plain = col + rim;
    [branch] if (glass.x > 0 && cov > 0) {
        float2 dir = d.yz / max(length(d.yz), 1e-4);
        plain = lerp(plain, refract_(p, d.x, dir, half_, col), glass.x);
    }
    float noise = frac(sin(dot(p + texel.zw, float2(12.9898, 78.233))) * 43758.5453) - 0.5;
    col = saturate(plain + noise / 255.0);
    float ca = cov * alpha;
    float sa = shadow * (1 - ca);
    float fade = 1;
    float2 along = edge.z > 0 ? float2(p.y, view.y) : float2(p.x, view.x);
    if (edge.x > 0) fade *= smoothstep(0, edge.x, along.x);
    if (edge.y > 0) fade *= smoothstep(0, edge.y, along.y - along.x);
    return float4(col * ca, ca + sa) * fade;
}
