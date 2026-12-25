// Every pill and panel is one signed-distance rounded rect. Shape 0 is the island;
// shapes with p.y > 0 melt into it when they get close.
struct Shape {
    float4 rect;   // x y w h (px)
    float4 p;      // radius, merge k, shadow strength, opacity
    float4 top;    // rgba
    float4 bot;    // rgba
    float4 glow;   // rgb + strength
    float4 glowp;  // centre x,y (0..1 of rect), radius (px), border alpha
};
cbuffer C : register(b0) {
    float4 view;   // w h count scale
    float4 bounds; // x0 y0 x1 y1 (px)
    float4 edge;   // left fade px, right fade px, 0, 0
    Shape s[40];
};

float4 vs(uint id : SV_VertexID) : SV_Position {
    float2 t = float2(id & 1, id >> 1);
    float2 px = lerp(bounds.xy, bounds.zw, t);
    return float4(px.x / view.x * 2 - 1, 1 - px.y / view.y * 2, 0, 1);
}

float sd(float2 p, float4 r, float rad) {
    float2 h = r.zw * 0.5;
    rad = min(rad, min(h.x, h.y));
    float2 q = abs(p - r.xy - h) - h + rad;
    return length(max(q, 0)) + min(max(q.x, q.y), 0) - rad;
}

float3 fill(float2 p, Shape a, out float alpha) {
    float t = saturate((p.y - a.rect.y) / max(a.rect.w, 1));
    float4 c = lerp(a.top, a.bot, smoothstep(0, 1, t));
    float2 g = a.rect.xy + a.glowp.xy * a.rect.zw;
    float f = saturate(1 - length((p - g) / max(a.glowp.z, 1)));
    c.rgb += a.glow.rgb * a.glow.a * f * f * (3 - 2 * f);
    alpha = c.a * a.p.w;
    return c.rgb;
}

float4 ps(float4 pos : SV_Position) : SV_Target {
    float2 p = pos.xy;
    int n = (int)view.z;
    float sc = view.w;
    float shadow = 0;
    float d = 1e6;
    float3 col = 0;
    float alpha = 0;
    float border = 0;

    float a0;
    float3 c0 = 0;
    float d0 = 1e6;
    if (n > 0) {
        d0 = sd(p, s[0].rect, s[0].p.x);
        c0 = fill(p, s[0], a0);
        d = d0; col = c0; alpha = a0; border = s[0].glowp.w;
    }
    [loop] for (int i = 0; i < n; i++) {
        Shape a = s[i];
        if (a.p.z > 0) {
            float2 q = p - float2(0, 6 * sc);
            float ds = max(sd(q, a.rect, a.p.x), 0) / (26 * sc);
            shadow = max(shadow, a.p.z * a.p.w * exp(-ds * ds * 3.2));
        }
        if (i == 0 || a.p.w <= 0.001) continue;
        float ai;
        float di = sd(p, a.rect, a.p.x);
        float3 ci = fill(p, a, ai);
        float k = a.p.y;
        if (k > 0) {
            float h = saturate(0.5 + 0.5 * (d0 - di) / k);
            float m = lerp(d0, di, h) - k * h * (1 - h);
            ci = lerp(c0, ci, h);
            ai = lerp(a0, ai, h);
            di = m;
        }
        // Where shapes overlap the more solid one shows, so that one fading out cuts no hole.
        float was = saturate(0.5 - d) * alpha, now = saturate(0.5 - di) * ai;
        if (now > was + 0.001 || (now > was - 0.001 && di < d)) { d = di; col = ci; alpha = ai; border = a.glowp.w; }
    }

    float cov = saturate(0.5 - d);
    float rim = saturate(1 - abs(d + 1.0)) * border;
    col += rim;
    float noise = frac(sin(dot(p, float2(12.9898, 78.233))) * 43758.5453) - 0.5;
    col = saturate(col + noise / 255.0);
    float ca = cov * alpha;
    float sa = shadow * (1 - ca);
    float fade = 1;
    if (edge.x > 0) fade *= smoothstep(0, edge.x, p.x);
    if (edge.y > 0) fade *= smoothstep(0, edge.y, view.x - p.x);
    return float4(col * ca, ca + sa) * fade;
}
