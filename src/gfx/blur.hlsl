// Two soft copies of the screen behind the bar, for glass.
Texture2D src : register(t0);
SamplerState smp : register(s0);
cbuffer C : register(b0) {
    float2 step; // one texel of the source, along the direction to blur in
    float centre;
    float unused;
    float4 offsets;
    float4 weights;
};

struct V {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD;
};

V vs(uint id : SV_VertexID) {
    V v;
    v.uv = float2((id << 1) & 2, id & 2);
    v.pos = float4(v.uv.x * 2 - 1, 1 - v.uv.y * 2, 0, 1);
    return v;
}

float4 ps(V v) : SV_Target {
    if (centre <= 0) {
        float4 c = 0;
        [unroll] for (int y = -1; y <= 1; y += 2)
            [unroll] for (int x = -1; x <= 1; x += 2) c += src.SampleLevel(smp, v.uv + step * float2(x, y), 0);
        return c * 0.25;
    }
    float4 c = src.SampleLevel(smp, v.uv, 0) * centre;
    [unroll] for (int i = 0; i < 4; i++) {
        float2 d = step * offsets[i];
        c += (src.SampleLevel(smp, v.uv - d, 0) + src.SampleLevel(smp, v.uv + d, 0)) * weights[i];
    }
    return c;
}
